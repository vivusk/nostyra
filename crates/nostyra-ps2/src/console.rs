//! The whole machine: its parts, its time, and what happens when.

use crate::bus::MEMORY_BYTES;
use crate::dma::Dma;
use crate::ee::cpu::Cpu;
use crate::gif::Path;
use crate::gs::registers::csr;
use crate::gs::Gs;
use crate::hardware::{irq, Loose};
use crate::ipu::Ipu;
use crate::kernel::Kernel;
use crate::screen::{self, Timing};
use crate::side::Side;
use crate::timers::Timer;
use crate::vif::Vif;
use crate::vu::Vu;

/// Cycles of the main processor in a second.
pub const CLOCK: u64 = 294_912_000;

/// What can happen at a time.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum Event {
    Vblank,
    VblankEnd,
    Dma0,
    Timer0 = Event::Dma0 as usize + 10,
    Alarm = Event::Timer0 as usize + 4,
    Side,
    Ipu,
    Count,
}

const EVENTS: usize = Event::Count as usize;

/// How code of the main processor and the vector units is run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Interpreter,
    Translated,
}

/// Counts for measuring.
#[derive(Clone, Copy, Default, Debug)]
pub struct Counts {
    /// Cycles in which the main processor had something to do.
    pub busy: u64,
    pub vu0_cycles: u64,
    pub vu1_cycles: u64,
    pub vu1_runs: u64,
    pub interrupts: u64,
    pub syscalls: u64,
    /// Seconds spent in the vector units and in the graphics front end.
    pub vu1_time: f64,
}

pub struct Console {
    /// Tells the discs and programs apart, for saved states.
    pub game: u64,
    pub cpu: Cpu,
    pub memory: Vec<u8>,
    pub vu0: Vu,
    pub vu1: Vu,
    /// Where `vcallmsr` starts the first vector unit.
    pub vu0_start: u32,
    pub vifs: [Vif; 2],
    pub gs: Gs,
    pub dma: Dma,
    pub timers: [Timer; 4],
    pub loose: Loose,
    pub kernel: Kernel,
    pub side: Side,
    pub ipu: Ipu,

    /// The third path to the graphics chip: its state, and data that waits.
    pub third_path: Path,
    pub third: Vec<u8>,
    pub third_at: usize,
    pub gif_masked: bool,
    pub first_path: Path,
    /// Channels whose end waits for a unit; those that go on with their chain.
    pub held_back: u32,
    pub resuming: u32,
    pub moving: Vec<u8>,

    /// When the second vector unit is done, and when its last program began.
    pub vu1_free_at: u64,
    pub vu1_begun_at: u64,

    /// The time at which the processor's slice ends.
    pub deadline: u64,
    pub events: [u64; EVENTS],
    /// Until when the answers that the program got from the hardware stay the same, unless
    /// an event comes before.
    pub holds_until: u64,
    pub line_seen: u64,
    pub fields: u64,
    /// When the next vertical blank begins.
    pub(crate) next_field: u64,
    /// How the television is driven.
    pub timing: Timing,

    pub way: Way,
    pub jit: crate::jit::Jit,
    pub(crate) plans: crate::ee::planned::Plans,
    /// What the program wrote for its makers to read.
    pub said: Vec<u8>,
    /// Things that went wrong or are not there yet, each once.
    pub notes: Vec<String>,
    pub counts: Counts,
    /// The program ended itself, or cannot go on.
    pub halted: bool,
}

kept!(Console {
    game, cpu, memory, vu0, vu1, vu0_start, vifs, gs, dma, timers, loose, kernel, side, ipu,
    third_path, third, third_at, gif_masked, first_path, held_back, resuming, moving,
    vu1_free_at, vu1_begun_at, deadline, events, holds_until, line_seen, fields, next_field,
    timing, halted
} but way, jit, plans, said, notes, counts);

impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}

impl Console {
    pub fn new() -> Self {
        let mut events = [u64::MAX; EVENTS];
        events[Event::Vblank as usize] = screen::NTSC.seen();
        Self {
            game: 0,
            cpu: Cpu::default(),
            memory: vec![0; MEMORY_BYTES],
            vu0: Vu::new(4 << 10),
            vu1: Vu::new(16 << 10),
            vu0_start: 0,
            vifs: Default::default(),
            gs: Gs::new(),
            dma: Dma::default(),
            timers: Default::default(),
            loose: Loose::default(),
            kernel: Kernel::default(),
            side: Side::default(),
            ipu: Ipu::default(),
            third_path: Path::default(),
            third: Vec::new(),
            third_at: 0,
            gif_masked: false,
            first_path: Path::default(),
            held_back: 0,
            resuming: 0,
            moving: Vec::new(),
            vu1_free_at: 0,
            vu1_begun_at: 0,
            deadline: 0,
            events,
            holds_until: u64::MAX,
            line_seen: 0,
            fields: 0,
            next_field: screen::NTSC.seen(),
            timing: screen::NTSC,
            way: Way::Interpreter,
            jit: crate::jit::Jit::default(),
            plans: Default::default(),
            said: Vec::new(),
            notes: Vec::new(),
            counts: Counts::default(),
            halted: false,
        }
    }

    /// The time, in cycles of the main processor.
    #[inline(always)]
    pub fn now(&self) -> u64 {
        self.deadline
            .wrapping_add_signed(-i64::from(self.cpu.slice))
    }

    /// Something is to be looked at as soon as the running block is over.
    pub fn look_soon(&mut self) {
        if self.cpu.slice > 0 {
            self.deadline = self.now();
            self.cpu.slice = 0;
        }
    }

    /// Sets the time of an event.
    pub fn plan(&mut self, event: usize, at: u64) {
        self.events[event] = at;
        if at < self.deadline {
            // The slice may be over already; then the time only goes on from here.
            let now = self.now();
            let at = at.max(now);
            self.cpu.slice = (at - now) as i32;
            self.deadline = at;
        }
    }

    pub fn note(&mut self, text: impl FnOnce() -> String) {
        if self.notes.len() < 500 {
            let text = text();
            if !self.notes.contains(&text) {
                self.notes.push(text);
            }
        }
    }

    /// An instruction that is none.
    pub fn stray(&mut self, code: u32) {
        let pc = self.cpu.pc;
        self.note(|| format!("no instruction: {code:08X} before {pc:08X}"));
    }

    pub fn breakpoint(&mut self, code: u32) {
        let pc = self.cpu.pc;
        self.note(|| format!("break {code:08X} before {pc:08X}"));
    }

    /// Runs until the next vertical blank begins, or until the program has to wait for the
    /// graphics card where nobody can: then the next call goes on.
    pub fn run_field(&mut self) {
        let field = self.fields;
        while self.fields == field && !self.halted && !self.gs.waits() {
            self.happen();
            self.serve();
            let next = self.events.iter().copied().min().unwrap_or(u64::MAX);
            let now = self.now();
            let length = next.saturating_sub(now).min(1 << 24);
            self.deadline = now + length;
            if self.kernel.idle() {
                self.cpu.slice = 0;
                continue;
            }
            self.cpu.slice = length as i32;
            match self.way {
                Way::Interpreter => self.run_plans(),
                Way::Translated => self.run_translated(),
            }
            self.counts.busy += self.now() - now;
        }
    }

    /// What was heard since this was last asked: 48,000 times a second left and right.
    pub fn take_sound(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.side.sound.heard)
    }

    pub fn events_at(&self, event: Event) -> u64 {
        self.events[event as usize]
    }

    /// Everything whose time has come.
    fn happen(&mut self) {
        let now = self.now();
        for event in 0..EVENTS {
            if self.events[event] > now {
                continue;
            }
            self.events[event] = u64::MAX;
            const DMA: usize = Event::Dma0 as usize;
            const TIMER: usize = Event::Timer0 as usize;
            const ALARM: usize = Event::Alarm as usize;
            const SIDE: usize = Event::Side as usize;
            match event {
                0 => self.vblank(now),
                1 => {
                    self.interrupt(irq::VBLANK_END);
                    self.side_field(1);
                }
                DMA..TIMER => self.channel_due(event - DMA),
                TIMER..ALARM => self.timer_due(event - TIMER),
                ALARM => self.alarm_due(),
                SIDE => self.side_due(),
                _ => self.ipu_goes_on(),
            }
        }
    }

    fn vblank(&mut self, now: u64) {
        self.fields += 1;
        let (field, seen) = (self.timing.field(), self.timing.seen());
        self.next_field += field;
        self.events[Event::Vblank as usize] = self.next_field;
        self.events[Event::VblankEnd as usize] = now + field - seen;
        self.gs.private.csr ^= csr::FIELD;
        self.gs.ask(csr::VSYNC);
        self.look_at_screen();
        self.gs.end_field(&self.timing);
        self.interrupt(irq::VBLANK);
        self.vblank_flag();
        self.side_field(0);
    }

    // ---- the vector units ----

    pub fn vu1_busy(&self) -> bool {
        self.now() < self.vu1_free_at
    }

    pub fn run_vu0(&mut self, pc: u32) {
        let cycles = match self.way {
            Way::Interpreter => self.vu0.run_planned(pc, &mut |_, _| {}),
            Way::Translated => self.run_unit_translated(0, pc),
        };
        self.counts.vu0_cycles += u64::from(cycles);
        // Whoever starts it waits for it sooner or later.
        self.cpu.slice -= cycles as i32;
    }

    /// Runs a program of the second unit; its packets go out on the first path.
    pub fn start_vu1(&mut self, pc: u32) {
        let begun = crate::time::seconds();
        let instead = self.gs.low.instead_of(&self.vu1.code, pc);
        let cycles = instead.unwrap_or_else(|| self.run_vu1(pc));
        if instead.is_none() {
            self.gs.low.ran(&self.vu1.code, pc, cycles);
        }
        self.counts.vu1_time += crate::time::seconds() - begun;
        self.look_at_screen();
        self.counts.vu1_cycles += u64::from(cycles);
        self.counts.vu1_runs += 1;
        self.vu1_begun_at = self.vu1_free_at.max(self.now());
        self.vu1_free_at = self.vu1_begun_at + u64::from(cycles);
    }

    fn run_vu1(&mut self, pc: u32) -> u32 {
        match self.way {
            Way::Interpreter => {
                let (gs, path) = (&mut self.gs, &mut self.first_path);
                self.vu1.run_planned(pc, &mut |vu, (at, _)| {
                    send(gs, path, &vu.data, at);
                })
            }
            Way::Translated => self.run_unit_translated(1, pc),
        }
    }

    /// The program memory of a vector unit is another one now.
    pub fn programs_changed(&mut self, unit: usize) {
        self.jit.programs_changed(unit);
        if unit == 1 {
            self.gs.low.programs_changed();
        }
    }

    /// Something else than the processor wrote to main memory.
    pub fn memory_changed(&mut self, at: u32, bytes: u32) {
        self.jit.memory_changed(at, bytes);
        self.plans.suspects.memory_changed(at, bytes);
    }
}

/// A packet out of the second unit's data memory, which it may wrap around.
pub fn send(gs: &mut Gs, path: &mut Path, data: &[u8], at: u32) {
    gs.low.packet();
    let mut at = (at as usize * 16) & (data.len() - 1);
    // No packet is longer than the memory.
    for _ in 0..2 {
        let used = path.take(gs, &data[at..], true);
        if path.idle() {
            return;
        }
        at = (at + used) & (data.len() - 1);
    }
    *path = Path::default();
}
