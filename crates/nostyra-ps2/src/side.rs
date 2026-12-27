//! The other computer in the console, which has the drive, the pads and the sound, as the
//! main program sees it: commands go there and answers come back. For now it is only a
//! description of what the answers are; its own processor comes later.

use crate::console::{Console, Event};
use crate::disc::Disc;
use crate::dma::SIF0;
use crate::services::drive::Stream;
use crate::services::pad::Port;
use std::collections::{BTreeMap, VecDeque};

/// Where commands arrive in its memory.
const COMMANDS: u32 = 0x0001_F000;
const MEMORY: usize = 2 << 20;
/// Memory for the arguments of each service, and where they begin.
const SERVICE_BYTES: u32 = 0x8000;
const FIRST_SERVICE: u32 = 0x0002_0000;
/// Memory that programs may ask for.
const HEAP: u32 = 0x0012_0000;

/// Cycles until an answer comes.
const ANSWER: u64 = 40_000;
const RESTART: u64 = 3_000_000;

const FLAG_READY: u32 = 0x1_0000;
const FLAG_COMMANDS: u32 = 0x2_0000;
const FLAG_STARTED: u32 = 0x4_0000;

/// Numbers of commands.
mod command {
    pub const CHANGE_ADDRESS: u32 = 0x8000_0000;
    pub const SET_REGISTER: u32 = 0x8000_0001;
    pub const INIT: u32 = 0x8000_0002;
    pub const RESET: u32 = 0x8000_0003;
    pub const RPC_END: u32 = 0x8000_0008;
    pub const BIND: u32 = 0x8000_0009;
    pub const CALL: u32 = 0x8000_000A;
    pub const OTHER_DATA: u32 = 0x8000_000C;
}

#[derive(Clone)]
struct Message {
    at: u64,
    /// Data for places in main memory, before the packet itself.
    data: Vec<(u32, Vec<u8>)>,
    packet: Vec<u8>,
    /// The other computer has started again.
    restarted: bool,
}

pub struct Side {
    pub memory: Vec<u8>,
    pub disc: Option<Disc>,
    flags: u32,
    registers: BTreeMap<u32, u32>,
    /// Where the main program wants its commands.
    main_buffer: u32,
    /// The main program can take a packet.
    ready: bool,
    out: VecDeque<Message>,
    services: BTreeMap<u32, u32>,
    pub heap: u32,
    pub open_files: BTreeMap<u32, (crate::disc::File, u32)>,
    pub modules: u32,
    /// Of the module that loads others.
    pub(crate) version: [u8; 4],
    /// Buttons held, a bit each and low when held; the sticks.
    pub buttons: u16,
    pub sticks: [u8; 4],
    pub(crate) pads: Vec<Port>,
    pub(crate) stream: Stream,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            memory: vec![0; MEMORY],
            disc: None,
            flags: FLAG_READY | FLAG_COMMANDS | FLAG_STARTED,
            registers: BTreeMap::new(),
            main_buffer: 0,
            ready: true,
            out: VecDeque::new(),
            services: BTreeMap::new(),
            heap: HEAP,
            open_files: BTreeMap::new(),
            modules: 0,
            version: *b"2000",
            buttons: 0xFFFF,
            sticks: [0x80; 4],
            pads: Vec::new(),
            stream: Stream::default(),
        }
    }
}

fn get(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn packet(command: u32, option: u32, words: &[u32]) -> Vec<u8> {
    let size = 16 + words.len() as u32 * 4;
    [size, 0, command, option]
        .iter()
        .chain(words)
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

impl Side {
    /// As it is after the console was switched on.
    pub fn started(&mut self) {
        self.flags = FLAG_READY | FLAG_COMMANDS | FLAG_STARTED;
    }

    pub fn word(&self, at: u32) -> u32 {
        get(&self.memory, at as usize & (MEMORY - 1))
    }

    /// Where the arguments of a service arrive.
    fn service_place(&mut self, service: u32) -> u32 {
        let next = FIRST_SERVICE + self.services.len() as u32 * SERVICE_BYTES;
        *self
            .services
            .entry(service)
            .or_insert(next.min(HEAP - SERVICE_BYTES))
    }
}

impl Console {
    pub(crate) fn side_register(&mut self, number: u32) -> u32 {
        match number {
            4 => self.side.flags,
            2 | 0x8000_0000 if !self.side.registers.contains_key(&number) => COMMANDS,
            _ => self.side.registers.get(&number).copied().unwrap_or(0),
        }
    }

    pub(crate) fn set_side_register(&mut self, number: u32, value: u32) -> u32 {
        match number {
            // Ones clear.
            4 => self.side.flags &= !value,
            _ => {
                self.side.registers.insert(number, value);
                if value == 0 {
                    self.side.registers.remove(&number);
                }
            }
        }
        0
    }

    /// `SifSetDma`: a list of places here, places there, sizes and attributes.
    pub(crate) fn send_to_side(&mut self, list: u32, count: u32) -> u32 {
        for i in 0..count.min(64) {
            let at = list.wrapping_add(i * 16);
            let [from, to, size] =
                std::array::from_fn(|i| self.read32(at.wrapping_add(i as u32 * 4)));
            let size = size.min(MEMORY as u32) as usize;
            let mut data = vec![0; size];
            if let Some(memory) = self.stretch(from & 0x1FFF_FFFF, size) {
                data.copy_from_slice(memory);
            }
            let place = to as usize & (MEMORY - 1);
            let room = (MEMORY - place).min(size);
            self.side.memory[place..place + room].copy_from_slice(&data[..room]);
            if place as u32 == COMMANDS {
                self.side_command(&data);
            }
        }
        1
    }

    fn side_command(&mut self, data: &[u8]) {
        let (number, option) = (get(data, 8), get(data, 12));
        match number {
            command::CHANGE_ADDRESS => self.side.main_buffer = get(data, 16),
            command::INIT if option == 0 => self.side.main_buffer = get(data, 16),
            command::INIT => {
                // Calls between the two work from now on.
                self.answer_main(Vec::new(), packet(command::SET_REGISTER, 0, &[0, 1]), 0);
            }
            command::SET_REGISTER => {}
            command::RESET => {
                let text = data.get(24..).unwrap_or_default();
                let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
                let text = String::from_utf8_lossy(&text[..end]).into_owned();
                self.note(|| format!("the other computer starts again: {text}"));
                self.look_for_versions(&text);
                let side = &mut self.side;
                side.flags = 0;
                side.registers.clear();
                side.out.clear();
                side.services.clear();
                side.open_files.clear();
                side.pads.clear();
                side.heap = HEAP;
                side.ready = true;
                let at = self.now() + RESTART;
                self.queue_message(Message {
                    at,
                    data: Vec::new(),
                    packet: Vec::new(),
                    restarted: true,
                });
            }
            command::BIND => {
                let service = get(data, 32);
                self.note(|| format!("service {service:08X}"));
                let place = self.side.service_place(service);
                // The number of the service stands for its description.
                let words = [
                    get(data, 16),
                    get(data, 20),
                    get(data, 24),
                    get(data, 28),
                    command::BIND,
                    service,
                    place,
                    place,
                ];
                self.answer_main(Vec::new(), packet(command::RPC_END, 0, &words), ANSWER);
            }
            command::CALL => {
                let [function, size, to, room] = std::array::from_fn(|i| get(data, 32 + i * 4));
                let service = get(data, 52);
                let place = self.side.service_place(service);
                let (result, more, time) = self.serve_call(service, function, place, size, room);
                let mut parts = more;
                if room > 0 && to != 0 {
                    let mut result = result;
                    result.resize(room as usize, 0);
                    parts.push((to, result));
                }
                let words = [
                    get(data, 16),
                    get(data, 20),
                    get(data, 24),
                    get(data, 28),
                    command::CALL,
                    0,
                    0,
                    0,
                ];
                self.answer_main(parts, packet(command::RPC_END, 0, &words), time);
            }
            command::OTHER_DATA => {
                let [from, to, size] = std::array::from_fn(|i| get(data, 32 + i * 4));
                let from = from as usize & (MEMORY - 1);
                let end = (from + size as usize).min(MEMORY);
                let part = self.side.memory[from..end].to_vec();
                let words = [
                    get(data, 16),
                    get(data, 20),
                    get(data, 24),
                    get(data, 28),
                    command::OTHER_DATA,
                    0,
                    0,
                    0,
                ];
                self.answer_main(
                    vec![(to, part)],
                    packet(command::RPC_END, 0, &words),
                    ANSWER,
                );
            }
            _ => self.note(|| format!("command {number:08X} to the other computer")),
        }
    }

    /// The other computer starts again with modules out of a file on the disc. Programs ask
    /// them for their version, which stands in each of them behind its name.
    fn look_for_versions(&mut self, text: &str) {
        let Some(disc) = &mut self.side.disc else {
            return;
        };
        let file = text
            .split_whitespace()
            .rev()
            .find_map(|part| disc.find(part));
        let Some(file) = file else {
            return;
        };
        const NAME: &[u8] = b"PsIIloadfile";
        let data = disc.read(file);
        let place = data.windows(NAME.len()).position(|part| part == NAME);
        let version = place.and_then(|at| {
            let rest = &data[at + NAME.len()..];
            let from = rest.iter().take(16).position(u8::is_ascii_digit)?;
            rest.get(from..from + 4)?.first_chunk::<4>()
        });
        if let Some(version) = version {
            self.side.version = *version;
        }
    }

    fn answer_main(&mut self, data: Vec<(u32, Vec<u8>)>, packet: Vec<u8>, time: u64) {
        let at = self.now() + ANSWER.max(time);
        self.queue_message(Message {
            at,
            data,
            packet,
            restarted: false,
        });
    }

    fn queue_message(&mut self, message: Message) {
        let out = &mut self.side.out;
        let place = out.iter().position(|other| other.at > message.at);
        out.insert(place.unwrap_or(out.len()), message);
        self.plan_side();
    }

    fn plan_side(&mut self) {
        let next = match self.side.out.front() {
            Some(message) if self.side.ready || message.restarted => message.at,
            _ => u64::MAX,
        };
        let next = next.max(self.now());
        self.plan(Event::Side as usize, next);
    }

    /// The main program can take the next packet.
    pub(crate) fn side_may_send(&mut self) {
        self.side.ready = true;
        self.plan_side();
    }

    pub fn side_due(&mut self) {
        let now = self.now();
        let due = self.side.out.front().is_some_and(|next| next.at <= now);
        if !due {
            return self.plan_side();
        }
        let Some(message) = self.side.out.pop_front() else {
            return;
        };
        if message.restarted {
            self.side.started();
            return self.plan_side();
        }
        for (to, part) in &message.data {
            self.put(*to, part);
        }
        let to = self.side.main_buffer;
        self.put(to, &message.packet);
        self.side.ready = false;
        self.channel_over(SIF0);
        self.plan_side();
    }

    /// Writes into main memory from outside.
    pub(crate) fn put(&mut self, to: u32, data: &[u8]) {
        if let Some(memory) = self.stretch(to & 0x1FFF_FFFF, data.len()) {
            memory.copy_from_slice(data);
        }
        self.memory_changed(to, data.len() as u32);
    }

    /// Channels between the two and to the picture decoder, started by hand.
    pub fn run_side_channel(&mut self, number: usize) {
        self.note(|| format!("channel {number} started by hand"));
        if number == SIF0 {
            self.side_may_send();
        }
    }
}
