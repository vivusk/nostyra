//! The link between the two computers, as the main program sees it: commands go there,
//! answers and data come back.

use super::loader::Asked;
use super::{Side, MEMORY, RATIO};
use crate::console::{Console, Event};
use crate::dma::SIF0;
use crate::services::card::Desk;

/// Where commands arrive in its memory.
const COMMANDS: u32 = 0x0001_F000;
/// Memory for the arguments of each service that is only described here, and where they
/// begin.
const SERVICE_BYTES: u32 = 0x1800;
const FIRST_SERVICE: u32 = 0x0002_0000;
const SERVICES: u32 = 20;

/// Cycles until an answer comes.
const ANSWER: u64 = 40_000;
const RESTART: u64 = 3_000_000;

pub const FLAG_READY: u32 = 0x1_0000;
pub const FLAG_COMMANDS: u32 = 0x2_0000;
pub const FLAG_STARTED: u32 = 0x4_0000;

/// Numbers of commands.
pub mod command {
    pub const CHANGE_ADDRESS: u32 = 0x8000_0000;
    pub const SET_REGISTER: u32 = 0x8000_0001;
    pub const INIT: u32 = 0x8000_0002;
    pub const RESET: u32 = 0x8000_0003;
    pub const RPC_END: u32 = 0x8000_0008;
    pub const BIND: u32 = 0x8000_0009;
    pub const CALL: u32 = 0x8000_000A;
    pub const OTHER_DATA: u32 = 0x8000_000C;
}

#[derive(Clone, Default)]
pub struct Message {
    /// In cycles of the main processor.
    pub at: u64,
    /// Data for places in main memory, before the packet itself.
    pub data: Vec<(u32, Vec<u8>)>,
    pub packet: Vec<u8>,
    /// The other computer has started again.
    pub restarted: bool,
    /// Its number, by which modules ask whether it has arrived, and a function to call then.
    pub number: u32,
    pub after: Option<[u32; 2]>,
    /// The other way: from, to and how much, for this thread.
    pub fetch: Option<([u32; 3], usize)>,
}

kept!(Message {
    at,
    data,
    packet,
    restarted,
    number,
    after,
    fetch
});

pub fn get(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn packet(command: u32, option: u32, words: &[u32]) -> Vec<u8> {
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
        let next = (self.services.len() as u32).min(SERVICES - 1);
        *self
            .services
            .entry(service)
            .or_insert(FIRST_SERVICE + next * SERVICE_BYTES)
    }

    /// Whether a service that no module offers is described here.
    fn describes(&self, service: u32) -> bool {
        match service {
            0x8000_0001 | 0x8000_0003 | 0x8000_0006 | 0x8000_0592..=0x8000_059F => true,
            // Modules for pads and cards are built in too, but have to be started.
            0x8000_0100 | 0x8000_0101 | 0x8000_010F | 0x8000_011F | 0x8000_0400 => {
                self.built_in.contains(&service)
            }
            _ => false,
        }
    }

    pub(crate) fn queue_message(&mut self, message: Message) {
        let out = &mut self.out;
        let place = out.iter().position(|other| other.at > message.at);
        out.insert(place.unwrap_or(out.len()), message);
    }

    /// The registers between the two: addresses of both, then flags of both.
    pub(crate) fn read_link(&mut self, number: u32) -> u32 {
        match number {
            3 => self.flags,
            _ => self.registers.get(&(number + 1)).copied().unwrap_or(0),
        }
    }

    pub(crate) fn write_link(&mut self, number: u32, value: u32) {
        match number {
            // This side sets its flags; the main program clears them.
            3 => self.flags |= value,
            2 => {
                let old = self.read_link(2);
                self.registers.insert(3, old & !value);
            }
            _ => {
                self.registers.insert(number + 1, value);
            }
        }
    }

    /// The main program's call that started a module is answered.
    pub(crate) fn tell_main_of_module(&mut self, number: u32, result: u32) {
        let Some((to, room, who)) = self.module_call_from_main.take() else {
            return;
        };
        let mut data = [number.to_le_bytes(), result.to_le_bytes()].concat();
        data.resize(room.max(8) as usize, 0);
        data.truncate(room as usize);
        let [a, b, c, d] = who;
        let words = [a, b, c, d, command::CALL, 0, 0, 0];
        let at = self.now() * RATIO + ANSWER;
        self.queue_message(Message {
            at,
            data: vec![(to, data)],
            packet: packet(command::RPC_END, 0, &words),
            ..Message::default()
        });
        self.look = true;
    }

    /// The main program loads a module, out of a file or out of memory here. An error is
    /// the number to answer at once.
    fn main_loads(&mut self, function: u32, at: u32) -> Result<(), u32> {
        let (path, first) = (self.text(at + 8), self.word(at));
        let length = if function == 6 {
            self.word(at + 4)
        } else {
            first
        };
        let arguments = self.stretch(at + 260, length.min(252)).to_vec();
        let built_in = path.to_ascii_lowercase().starts_with("rom");
        if function != 6 && built_in {
            self.note(|| format!("built-in module {path}"));
            let upper = path.to_ascii_uppercase();
            if upper.contains("PADMAN") {
                self.built_in
                    .extend([0x8000_0100, 0x8000_0101, 0x8000_010F, 0x8000_011F]);
            }
            if upper.contains("MCSERV") {
                self.built_in.push(0x8000_0400);
            }
            self.modules += 1;
            return Err(self.modules);
        }
        let number = if function == 6 {
            let data = self.stretch(first, MEMORY as u32).to_vec();
            self.load_module(&data, None)
        } else {
            match self.read_file(&path) {
                Some(data) => self.load_module(&data, None),
                None => {
                    self.note(|| format!("no module {path}"));
                    super::system::error::NO_FILE
                }
            }
        };
        if number as i32 <= 0 {
            return Err(number);
        }
        let started = self.start_module(number, &path, &arguments, Asked::Main);
        if started as i32 <= 0 {
            Err(started)
        } else {
            Ok(())
        }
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
        self.catch_up_side();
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
        self.plan_side();
        1
    }

    /// The other computer runs up to now.
    fn catch_up_side(&mut self) {
        let now = self.now();
        self.side.run_until(now / RATIO);
    }

    /// The picture is over (0), or a new one begins (1).
    pub(crate) fn side_field_turn(&mut self, kind: u32) {
        self.catch_up_side();
        self.side.field_turn(kind);
        self.side.run_sound();
        self.plan_side();
        self.said.append(&mut self.side.said);
        for note in std::mem::take(&mut self.side.notes) {
            self.note(|| format!("other computer: {note}"));
        }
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
            command::SET_REGISTER => self.side.command_register(get(data, 16), get(data, 20)),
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
                side.file_results = 0;
                side.pads.clear();
                side.built_in.clear();
                side.desk = Desk::default();
                side.module_call_from_main = None;
                side.ready = true;
                side.start_system();
                let at = self.now() + RESTART;
                self.side.queue_message(Message {
                    at,
                    restarted: true,
                    ..Message::default()
                });
            }
            command::BIND => {
                let service = get(data, 32);
                // One that nobody offers yet has no description; programs ask again. The
                // number of a described one stands for its description.
                let known = self.side.server(service);
                let [service, place] = match known {
                    Some(both) => both,
                    None if self.side.describes(service) => {
                        [service, self.side.service_place(service)]
                    }
                    None => {
                        self.note(|| format!("no service {service:08X} yet"));
                        [0, 0]
                    }
                };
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
            command::CALL if self.side.server_called(get(data, 52), data) => {}
            command::CALL => {
                let [function, size, to, room] = std::array::from_fn(|i| get(data, 32 + i * 4));
                let service = get(data, 52);
                let place = self.side.service_place(service);
                if service == 0x8000_0006 && matches!(function, 0 | 6) {
                    let who = std::array::from_fn(|i| get(data, 16 + i * 4));
                    self.side.module_call_from_main = Some((to, room.min(1 << 16), who));
                    if let Err(number) = self.side.main_loads(function, place) {
                        self.side.tell_main_of_module(number, 0);
                    }
                    return;
                }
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
            _ if self.side.command_arrived(number, data) => {}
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

    pub(crate) fn answer_main(&mut self, data: Vec<(u32, Vec<u8>)>, packet: Vec<u8>, time: u64) {
        let at = self.now() + ANSWER.max(time);
        self.side.queue_message(Message {
            at,
            data,
            packet,
            ..Message::default()
        });
        self.plan_side();
    }

    /// When the other computer has something to do or to tell next.
    fn plan_side(&mut self) {
        let message = match self.side.out.front() {
            Some(message) if self.side.ready || message.packet.is_empty() => message.at,
            _ => u64::MAX,
        };
        let turn = self.side.next_turn().saturating_mul(RATIO);
        let next = message.min(turn).max(self.now() + 1);
        self.plan(Event::Side as usize, next);
    }

    /// The main program can take the next packet.
    pub(crate) fn side_may_send(&mut self) {
        self.side.ready = true;
        self.plan_side();
    }

    pub fn side_due(&mut self) {
        self.catch_up_side();
        let now = self.now();
        while let Some(front) = self.side.out.front() {
            if front.at > now || !self.side.ready && !front.packet.is_empty() {
                break;
            }
            let Some(message) = self.side.out.pop_front() else {
                break;
            };
            self.deliver(&message);
        }
        self.plan_side();
    }

    fn deliver(&mut self, message: &Message) {
        if message.restarted {
            self.side.started();
            return;
        }
        for (to, part) in &message.data {
            self.put(*to, part);
        }
        if let Some(([from, to, bytes], thread)) = message.fetch {
            let part = self.stretch(from & 0x1FFF_FFFF, bytes as usize);
            let part = part.map(|part| part.to_vec()).unwrap_or_default();
            self.side.put(to, &part);
            self.side.fetched(thread);
        }
        self.side.message_gone(message);
        if !message.packet.is_empty() {
            let to = self.side.main_buffer;
            self.put(to, &message.packet);
            self.side.ready = false;
            self.channel_over(SIF0);
        }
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
