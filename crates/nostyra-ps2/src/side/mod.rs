//! The other computer in the console, which has the drive, the pads, the cards and the
//! sound: a slower processor with memory of its own. Modules that games bring on the disc
//! run on it as they are; the ones that a console has built in, its system among them, are
//! written here in `system`.

mod bus;
pub(crate) mod card;
mod clock;
mod cpu;
mod dma;
pub(crate) mod link;
mod loader;
mod pad;
mod serial;
mod sound;
mod system;
#[cfg(test)]
mod tests;
mod timers;

use crate::disc::Disc;
use crate::services::card::Desk;
use crate::services::drive::Stream;
use crate::services::pad::Port;
use cpu::{Cpu, Stop};
use link::{Message, FLAG_COMMANDS, FLAG_READY, FLAG_STARTED};
use std::collections::{BTreeMap, VecDeque};
use system::System;

pub const MEMORY: usize = 2 << 20;
/// Cycles of the main processor for one here.
pub const RATIO: u64 = 8;
/// While it has something to do, it runs this many cycles at a time.
const TURN: u64 = 1024;

/// Something that happens at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Due {
    Dma(usize),
    Timer(usize),
    /// A thread has waited long enough.
    Wake(usize),
    Alarm(u32),
    /// The answers on the serial port are there.
    #[default]
    Serial,
    /// The drive has done what it was told.
    Drive,
    /// The sound chip has to be looked after.
    Sound,
    /// Data has reached the main processor's memory, and a function wants to know it.
    Sent(u32, u32),
}

kept_choice!(Due {
    0 Dma(channel),
    1 Timer(number),
    2 Wake(thread),
    3 Alarm(number),
    4 Serial,
    5 Drive,
    6 Sound,
    7 Sent(function, argument),
});

/// The interrupt controller.
#[derive(Clone, Default, PartialEq, Debug)]
struct Lines {
    stat: u32,
    mask: u32,
    on: bool,
}

kept!(Lines { stat, mask, on });

/// What somebody does with a pad.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Held {
    pub plugged: bool,
    /// A bit for each button, low when it is held.
    pub buttons: u16,
    /// Right and down of the right stick, then of the left one.
    pub sticks: [u8; 4],
}

impl Default for Held {
    fn default() -> Self {
        Self {
            plugged: true,
            buttons: 0xFFFF,
            sticks: [0x80; 4],
        }
    }
}

pub struct Side {
    pub memory: Vec<u8>,
    scratch: Vec<u8>,
    pub(crate) cpu: Cpu,
    /// Its time in cycles, and those that the running processor used since.
    time: u64,
    used: u32,
    /// The processor is to stop: there is something to look at.
    look: bool,
    due: Vec<(u64, Due)>,
    io: Lines,
    dma: dma::Dma,
    timers: [timers::Timer; 6],
    serial: serial::Serial,
    pub(crate) sound: sound::Sound,
    pub(crate) system: System,

    pub disc: Option<Disc>,
    flags: u32,
    registers: BTreeMap<u32, u32>,
    /// Where the main program wants its commands.
    main_buffer: u32,
    /// The main program can take a packet.
    ready: bool,
    out: VecDeque<Message>,
    /// The services that are described rather than run, and where their arguments go.
    services: BTreeMap<u32, u32>,
    /// Services of built-in modules that were started.
    built_in: Vec<u32>,
    /// The main program waits for a module's start: where the result goes, and who asked.
    module_call_from_main: Option<(u32, u32, [u32; 4])>,
    pub open_files: BTreeMap<u32, (crate::disc::File, u32)>,
    /// Where results of file functions go, in main memory, if the program wants them there.
    pub(crate) file_results: u32,
    pub modules: u32,
    /// Of the module that loads others.
    pub(crate) version: [u8; 4],
    pub held: [Held; 2],
    clock: clock::Clock,
    pub(crate) pads: Vec<Port>,
    /// What the built-in modules for memory cards remember.
    pub(crate) desk: Desk,
    pub(crate) stream: Stream,

    /// Things to tell, each once.
    pub notes: Vec<String>,
    pub said: Vec<u8>,
    /// Cycles in which it had something to do, and seconds that took.
    pub busy: u64,
    pub seconds: f64,
}

kept!(Side { memory, scratch, cpu, time, used, look, due, io, dma, timers, serial, sound, system, flags, registers, main_buffer, ready, out, services, built_in, module_call_from_main, open_files, file_results, modules, version, clock, pads, desk, stream } but disc, held, notes, said, busy, seconds);

impl Default for Side {
    fn default() -> Self {
        Self {
            memory: vec![0; MEMORY],
            scratch: vec![0; 1024],
            cpu: Cpu::default(),
            time: 0,
            used: 0,
            look: false,
            due: Vec::new(),
            io: Lines::default(),
            dma: dma::Dma::default(),
            timers: Default::default(),
            serial: serial::Serial::default(),
            sound: sound::Sound::default(),
            system: System::default(),
            disc: None,
            flags: FLAG_READY | FLAG_COMMANDS | FLAG_STARTED,
            registers: BTreeMap::new(),
            main_buffer: 0,
            ready: true,
            out: VecDeque::new(),
            services: BTreeMap::new(),
            built_in: Vec::new(),
            module_call_from_main: None,
            open_files: BTreeMap::new(),
            file_results: 0,
            modules: 0,
            version: *b"2000",
            held: [
                Held::default(),
                Held {
                    plugged: false,
                    ..Held::default()
                },
            ],
            clock: clock::Clock::default(),
            pads: Vec::new(),
            desk: Desk::default(),
            stream: Stream::default(),
            notes: Vec::new(),
            said: Vec::new(),
            busy: 0,
            seconds: 0.0,
        }
    }
}

impl Side {
    /// Whether this may have come out of a program: see `state`.
    pub fn is_possible(&self) -> bool {
        let latest = self.time + (1 << 32);
        self.memory.len() == MEMORY
            && self.scratch.len() == 1024
            && self.cpu.r[0] == 0
            && self.time <= 1 << 60
            && self.due.iter().all(|(_, due)| self.can_be_due(due))
            && self.due.iter().all(|(at, _)| *at <= 1 << 60)
            && self.timers.iter().all(|timer| timer.is_possible(latest))
            && self.serial.is_possible()
            && self.desk.is_possible()
            && self.sound.is_possible(self.time)
            && self.system.is_possible()
            && (0..1 << 40).contains(&self.clock.0)
    }

    fn can_be_due(&self, due: &Due) -> bool {
        match *due {
            Due::Dma(number) => number < dma::CHANNELS,
            Due::Timer(number) => number < self.timers.len(),
            Due::Wake(thread) => thread < self.system.threads.len(),
            _ => true,
        }
    }

    /// Puts a memory card into a slot, a new one without `data`. False if this is not what
    /// a card holds.
    pub fn insert_card(&mut self, slot: usize, data: Option<Vec<u8>>) -> bool {
        let Some(card) = self.serial.cards.get_mut(slot) else {
            return false;
        };
        match data {
            Some(data) => card.insert(data).is_some(),
            None => {
                card.insert_new();
                true
            }
        }
    }

    /// What the card in a slot holds.
    pub fn card(&self, slot: usize) -> Option<&[u8]> {
        self.serial.cards.get(slot)?.data()
    }

    pub fn card_data(&mut self, slot: usize) -> Option<&mut [u8]> {
        self.serial.cards.get_mut(slot)?.data_mut()
    }

    /// Takes the cards and what is held from a console that was switched off.
    pub fn take_over(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.serial.cards, &mut old.serial.cards);
        self.held = old.held;
    }

    /// What does not belong to a saved state stays as it is.
    pub fn keep_surroundings(&mut self, old: &mut Self) {
        self.disc = old.disc.take();
        self.held = old.held;
        self.notes = std::mem::take(&mut old.notes);
        self.said = std::mem::take(&mut old.said);
        (self.busy, self.seconds) = (old.busy, old.seconds);
    }

    /// What the clock shows, as the drive tells it.
    pub fn time_and_date(&self) -> [u8; 8] {
        self.clock.at(self.now())
    }

    pub(crate) fn time_for_cards(&self) -> [u8; 8] {
        self.clock.for_cards(self.now())
    }

    pub(crate) fn desk_and_cards(&mut self) -> (&mut Desk, &mut [card::Card]) {
        (&mut self.desk, &mut self.serial.cards)
    }

    /// Sets the clock, in seconds since 1970.
    pub fn set_clock(&mut self, seconds: i64) {
        self.clock = clock::Clock(seconds);
    }

    /// How strongly the big and the small motor of a pad run.
    pub fn rumble(&self, port: usize) -> [u8; 2] {
        let [small, big] = self.serial.pads[port & 1].rumble;
        [big, small]
    }

    /// Whether the card in a slot was written since this was last asked.
    pub fn card_changed(&mut self, slot: usize) -> bool {
        let card = self.serial.cards.get_mut(slot);
        card.is_some_and(card::Card::take_changed)
    }

    fn note(&mut self, text: impl FnOnce() -> String) {
        if self.notes.len() < 300 {
            let text = text();
            if !self.notes.contains(&text) {
                self.notes.push(text);
            }
        }
    }

    fn now(&self) -> u64 {
        self.time + u64::from(self.used)
    }

    fn plan(&mut self, cycles: u64, due: Due) {
        self.due.push((self.now() + cycles, due));
        self.look = true;
    }

    fn cancel(&mut self, due: Due) {
        self.due.retain(|(_, other)| *other != due);
    }

    /// An interrupt line goes up.
    fn interrupt(&mut self, line: u32) {
        self.io.stat |= 1 << line;
        self.look = true;
    }

    /// Runs up to a time. Whoever calls it has seen to it that nothing from outside comes
    /// before.
    pub fn run_until(&mut self, target: u64) {
        let begun = crate::time::seconds();
        self.time += u64::from(std::mem::take(&mut self.used));
        while self.time < target {
            self.happen();
            self.system_turn();
            let next = self.due.iter().map(|(at, _)| *at).min();
            let end = next.unwrap_or(u64::MAX).clamp(self.time + 1, target);
            if self.system.idle() {
                self.time = end;
                continue;
            }
            let (used, stop) = self.run_cpu((end - self.time) as u32);
            self.used = 0;
            self.time += u64::from(used);
            self.busy += u64::from(used);
            if let Stop::Call(number) = stop {
                self.call(number);
                self.time += u64::from(std::mem::take(&mut self.used));
            }
        }
        self.seconds += crate::time::seconds() - begun;
    }

    /// When it wants to run again, if nothing comes from outside.
    fn next_turn(&self) -> u64 {
        if !self.system.idle() {
            return self.time + TURN;
        }
        self.due
            .iter()
            .map(|(at, _)| *at)
            .min()
            .unwrap_or(u64::MAX / RATIO)
    }

    fn happen(&mut self) {
        let mut i = 0;
        while i < self.due.len() {
            if self.due[i].0 > self.time {
                i += 1;
                continue;
            }
            let (_, due) = self.due.remove(i);
            match due {
                Due::Dma(number) => self.channel_done(number),
                Due::Timer(number) => self.timer_due(number),
                Due::Wake(thread) => self.delay_over(thread),
                Due::Alarm(number) => self.alarm_due(number),
                Due::Serial => self.serial_done(),
                Due::Sound => self.sound_due(),
                Due::Drive => self.drive_done(),
                Due::Sent(function, argument) => self.sent(function, argument),
            }
            // Others may have been planned or cancelled.
            i = 0;
        }
    }
}
