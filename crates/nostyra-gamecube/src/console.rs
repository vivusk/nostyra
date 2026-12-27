//! The whole machine, and what happens when.

use crate::blocks::{ends_block, may_end_block, LONGEST};
use crate::cpu::{msr, vector, Cpu};
use crate::decoded::Decoded;
use crate::disc::Disc;
use crate::dsp::Dsp;
use crate::exi::Exi;
use crate::gx::Gx;
use crate::hw::Hw;
use crate::model::Model;
use crate::pages::{self, Pages};
use crate::rounds::Rounds;
use crate::sound::Sound;
use crate::stream::Stream;
use crate::wii::Wii;
use nostyra_core_kit::state_codec::StateCodec;

/// The time base and the decrementer count at a quarter of the bus clock.
pub const CYCLES_PER_TICK: u64 = 12;
/// What an instruction costs. The real processor does up to two at once and then waits
/// for memory; with two cycles each, the sound of a game's film had gaps.
pub const CYCLES_PER_INSTRUCTION: i32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Line,
    Decrementer,
    Disc,
    AudioBlock,
    CardA,
    CardB,
    StreamCount,
    /// Only on the Wii, and in its own part of a state.
    Mail,
    Radio,
}

const EVENTS: [Event; 9] = [
    Event::Line,
    Event::Decrementer,
    Event::Disc,
    Event::AudioBlock,
    Event::CardA,
    Event::CardB,
    Event::StreamCount,
    Event::Mail,
    Event::Radio,
];
/// How many of them the GameCube has.
const SHARED: usize = 7;

/// What was done, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub instructions: u64,
    pub idle_cycles: u64,
    pub interrupts: u64,
}

pub struct Console {
    pub cpu: Cpu,
    pub ram: Vec<u8>,
    pub cache: Vec<u8>,
    /// Which instructions reach out of memory, for the translator.
    #[cfg(target_arch = "wasm32")]
    pub sites: crate::jit::sites::Sites,
    pub hw: Hw,
    pub gx: Gx,
    pub exi: Exi,
    pub dsp: Dsp,
    pub stream: Stream,
    pub sound: Sound,
    pub disc: Option<Disc>,
    pub wii: Option<Box<Wii>>,
    /// The disc's name for the game, its maker, the disc's number and its version.
    pub game: [u8; 8],
    /// When the present slice ends, in cycles.
    slice_end: u64,
    due: [u64; EVENTS.len()],
    /// The time base at time 0.
    pub time_offset: u64,
    pub counts: Counts,
    pub fields: u64,
    pub notes: Vec<String>,
    /// Lines of code that the program declared changed, for translated code to forget.
    pub changed_code: Vec<u32>,
    /// Lines of code that cleared themselves while they ran, see `clear_line`.
    pub cleared_code: Vec<(u32, [u8; 32])>,
    /// Blocks that the interpreter knows.
    pub decoded: Decoded,
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "wasm32",
        all(target_arch = "aarch64", unix)
    ))]
    pub jit: Option<Box<crate::jit::Jit>>,
    pub rounds: Rounds,
    pub pages: Pages,
    /// The longest slice in cycles; short ones are for finding mistakes.
    pub longest_slice: u64,
}

impl Console {
    pub fn new() -> Self {
        Self::of(Model::GameCube)
    }

    pub fn of(model: Model) -> Self {
        let mut console = Self {
            cpu: Cpu::default(),
            ram: vec![0; model.memory_bytes()],
            cache: vec![0; crate::bus::CACHE_BYTES],
            #[cfg(target_arch = "wasm32")]
            sites: crate::jit::sites::Sites::default(),
            hw: Hw::of(model),
            gx: Gx::default(),
            exi: Exi::default(),
            dsp: Dsp::of(model),
            stream: Stream::default(),
            sound: Sound::of(model),
            disc: None,
            wii: None,
            game: [0; 8],
            slice_end: 0,
            due: [u64::MAX; EVENTS.len()],
            time_offset: 0,
            counts: Counts::default(),
            fields: 0,
            notes: Vec::new(),
            changed_code: Vec::new(),
            cleared_code: Vec::new(),
            decoded: Decoded::default(),
            #[cfg(any(
                target_arch = "x86_64",
                target_arch = "wasm32",
                all(target_arch = "aarch64", unix)
            ))]
            jit: None,
            rounds: Rounds::default(),
            pages: Pages::new(),
            longest_slice: 100_000,
        };
        let line = console.hw.cycles_per_line();
        console.schedule(Event::Line, line);
        console
    }

    /// Something unexpected, told once.
    pub fn note(&mut self, text: impl FnOnce() -> String) {
        if self.notes.len() < 200 {
            let text = text();
            if !self.notes.contains(&text) {
                self.notes.push(text);
            }
        }
    }

    pub fn now(&self) -> u64 {
        self.slice_end.wrapping_sub(self.cpu.slice as i64 as u64)
    }

    pub fn time_base(&self) -> u64 {
        self.time_offset.wrapping_add(self.now() / CYCLES_PER_TICK)
    }

    /// Ends the slice now, so that `run` looks at interrupts and events.
    pub fn end_slice(&mut self) {
        self.slice_end = self.now();
        self.cpu.slice = 0;
    }

    pub fn schedule(&mut self, event: Event, cycles: u64) {
        self.due[event as usize] = self.now() + cycles;
        self.end_slice();
    }

    pub fn cancel(&mut self, event: Event) {
        self.due[event as usize] = u64::MAX;
    }

    /// Cycles until an event.
    pub fn until(&self, event: Event) -> u64 {
        self.due[event as usize].saturating_sub(self.now())
    }

    pub fn look_for_interrupts(&mut self) {
        if self.cpu.msr & msr::EE != 0 && (self.interrupts() != 0 || self.hw.decrementer_due) {
            self.end_slice();
        }
    }

    /// Runs until the picture's next field.
    pub fn run_field(&mut self) {
        let field = self.fields;
        while self.fields == field {
            self.run_slice();
        }
    }

    pub fn run_slice(&mut self) {
        if self.cpu.msr & msr::EE != 0 {
            let pc = self.cpu.pc;
            if self.interrupts() != 0 {
                self.counts.interrupts += 1;
                self.rounds.end();
                self.cpu.interrupt(vector::EXTERNAL, pc, 0);
            } else if std::mem::take(&mut self.hw.decrementer_due) {
                self.rounds.end();
                self.cpu.interrupt(vector::DECREMENTER, pc, 0);
            }
        }
        let now = self.now();
        let next = self.due.iter().copied().min().unwrap_or(now);
        let length = next.saturating_sub(now).min(self.longest_slice);
        self.slice_end = now + length;
        self.cpu.slice = length as i32;
        self.skip_rounds();
        #[cfg(any(
            target_arch = "x86_64",
            target_arch = "wasm32",
            all(target_arch = "aarch64", unix)
        ))]
        if let Some(jit) = self.jit.take() {
            self.jit = Some(jit.run(self));
        } else {
            self.interpret();
        }
        #[cfg(not(any(
            target_arch = "x86_64",
            target_arch = "wasm32",
            all(target_arch = "aarch64", unix)
        )))]
        self.interpret();
        self.run_commands();
        self.run_dsp();
        let now = self.now();
        for event in EVENTS {
            if self.due[event as usize] <= now {
                let due = std::mem::replace(&mut self.due[event as usize], u64::MAX);
                self.happen(event, due);
            }
        }
    }

    /// Saves or loads what the machine's clock says.
    pub fn sync_time(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.slice_end);
        for due in &mut self.due[..SHARED] {
            codec.item(due);
        }
        codec.item(&mut self.time_offset);
        codec.item(&mut self.fields);
    }

    /// When what only the Wii has is due.
    pub fn wii_due(&self) -> [u64; 2] {
        [Event::Mail, Event::Radio].map(|event| self.due[event as usize])
    }

    pub fn set_wii_due(&mut self, due: [u64; 2]) {
        for (event, due) in [Event::Mail, Event::Radio].into_iter().zip(due) {
            self.due[event as usize] = due;
        }
    }

    /// Before a state is loaded: everything that was worked out from the old one goes.
    pub fn forget_everything(&mut self) {
        self.changed_code.clear();
        self.cleared_code.clear();
        self.decoded.clear();
        self.rounds.forget();
        self.pages.forget();
        #[cfg(any(
            target_arch = "x86_64",
            target_arch = "wasm32",
            all(target_arch = "aarch64", unix)
        ))]
        if let Some(jit) = &mut self.jit {
            jit.clear();
        }
    }

    /// After a state was loaded: a damaged one must not stop the clock or let anything
    /// run for ages.
    pub fn bring_into_range(&mut self) {
        const LONG: u64 = 1 << 62;
        self.cpu.slice = self.cpu.slice.clamp(-1_000_000, 0);
        self.slice_end = self.slice_end.min(LONG);
        let now = self.now();
        for due in self.due.iter_mut().filter(|due| **due != u64::MAX) {
            *due = (*due).clamp(now.saturating_sub(1_000_000), LONG);
        }
        let line = &mut self.due[Event::Line as usize];
        *line = (*line).min(now + self.hw.cycles_per_line());
        self.dsp.bring_into_range(now);
        self.stream
            .bring_into_range(now / self.hw.model.cycles_at_48(), now);
        self.sound.start_over(now);
    }

    /// `due` is a little before now. What happens again and again counts from there.
    fn happen(&mut self, event: Event, due: u64) {
        match event {
            Event::Line => {
                self.due[event as usize] = due + self.hw.cycles_per_line();
                self.next_line();
            }
            Event::Decrementer => self.hw.decrementer_due = true,
            Event::Disc => self.disc_done(),
            Event::AudioBlock => self.audio_block_done(due),
            Event::CardA => self.card_done(0),
            Event::CardB => self.card_done(1),
            Event::StreamCount => self.count_arrived(),
            Event::Mail => self.mail(),
            Event::Radio => self.radio(due),
        }
    }

    /// Runs one block. False if the program left memory.
    pub fn interpret_block(&mut self) -> bool {
        let start = self.cpu.pc;
        for done in 1..=LONGEST {
            let pc = self.cpu.pc;
            let Some(code) = self.code_at(pc) else {
                self.note(|| format!("the program left memory: {pc:08X}"));
                self.idle();
                return false;
            };
            self.cpu.slice -= CYCLES_PER_INSTRUCTION;
            self.counts.instructions += 1;
            self.execute(code);
            if may_end_block(code) && ends_block(code)
                || self.cpu.pc != pc.wrapping_add(4)
                || done == LONGEST
            {
                if self.cpu.pc == start
                    && self.cpu.slice > 0
                    && self.waits(start, pc)
                    && self.waits_for_memory(start)
                {
                    self.idle();
                }
                break;
            }
        }
        true
    }

    /// Lets the rest of the slice pass.
    pub fn idle(&mut self) {
        self.counts.idle_cycles += self.cpu.slice.max(0) as u64;
        self.cpu.slice = 0;
    }

    /// Code changed: what was translated of it is not valid any more.
    pub fn forget_code(&mut self, at: u32, _bytes: u32) {
        self.rounds.reached_out = true;
        self.cleared_code
            .retain(|(line, _)| *line != at & 0x3FFF_FFE0);
        self.changed_code.push(at);
    }

    pub fn read_spr(&mut self, number: u32) -> u32 {
        match number {
            1 => self.cpu.xer(),
            8 => self.cpu.lr,
            9 => self.cpu.ctr,
            18 => self.cpu.dsisr,
            19 => self.cpu.dar,
            22 => {
                self.rounds.reached_out = true;
                (self.until(Event::Decrementer) / CYCLES_PER_TICK) as u32
            }
            26 => self.cpu.srr0,
            27 => self.cpu.srr1,
            // Version of the processor.
            287 => match self.hw.model {
                Model::GameCube => 0x0008_3214,
                Model::Wii => 0x0008_7102,
            },
            912..=919 => self.cpu.gqr[(number - 912) as usize],
            _ => self.cpu.spr[(number & 1023) as usize],
        }
    }

    pub fn write_spr(&mut self, number: u32, value: u32) {
        self.rounds.reached_out |= matches!(number, 22 | 284 | 285 | 921 | 923);
        match number {
            1 => self.cpu.set_xer(value),
            8 => self.cpu.lr = value,
            9 => self.cpu.ctr = value,
            18 => self.cpu.dsisr = value,
            19 => self.cpu.dar = value,
            22 => {
                self.hw.decrementer_due = false;
                self.schedule(Event::Decrementer, (u64::from(value) + 1) * CYCLES_PER_TICK);
            }
            26 => self.cpu.srr0 = value,
            27 => self.cpu.srr1 = value,
            284 | 285 => {
                let time = self.time_base();
                let wanted = if number == 284 {
                    time & !0xFFFF_FFFF | u64::from(value)
                } else {
                    time & 0xFFFF_FFFF | u64::from(value) << 32
                };
                self.time_offset = self.time_offset.wrapping_add(wanted.wrapping_sub(time));
            }
            912..=919 => self.cpu.gqr[(number - 912) as usize] = value,
            // The length starts a copy between memory and the locked cache.
            923 => {
                self.cpu.spr[923] = value & !2;
                if value & 2 != 0 {
                    self.cache_copy(self.cpu.spr[922], value);
                }
            }
            // The gather pipe is always taken as empty.
            921 => {
                self.cpu.spr[921] = value & !1;
                self.cpu.pipe_bytes = 0;
            }
            pages::TABLES => {
                self.cpu.spr[number as usize] = value;
                self.pages.forget();
            }
            _ => self.cpu.spr[(number & 1023) as usize] = value,
        }
    }

    fn cache_copy(&mut self, upper: u32, lower: u32) {
        let lines = (upper & 0x1F) << 2 | lower >> 2 & 3;
        let bytes = if lines == 0 { 128 } else { lines } * 32;
        let (mut ram, mut cache) = (upper & !0x1F, lower & !0x1F);
        for _ in 0..bytes / 4 {
            if lower & 0x10 != 0 {
                let value = self.read32(ram | 0x8000_0000);
                self.write32(cache, value);
            } else {
                let value = self.read32(cache);
                self.write32(ram | 0x8000_0000, value);
            }
            ram = ram.wrapping_add(4);
            cache = cache.wrapping_add(4);
        }
    }
}

impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}
