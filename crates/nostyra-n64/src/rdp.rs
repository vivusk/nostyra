//! The RDP: its registers and the stream of commands.
//!
//! Commands are carried out as soon as they arrive, or given to a thread that draws, because
//! the picture has to be in RAM when the game looks at it. The time they would take is added
//! up for the interrupt at the end of the list.

use std::time::Instant;

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console, Event, CPU_CLOCK, NEVER};
use crate::profile::Unit;
use crate::rdp_helper::Helper;
use crate::rdp_pipeline::{length, Pipeline};
use crate::save_state::fields;
use crate::who_draws::Judge;

/// How much work may lie before the RDP, in cycles of the CPU. That is far more than any game
/// orders at once. Lists of garbage, which have no end, are drawn bit by bit.
const MOST_WORK: u64 = CPU_CLOCK / 4;

/// Words of the longest command, a triangle with everything.
const LONGEST: usize = 22;

mod dpc_status {
    pub const FROM_DMEM: u32 = 1;
    pub const FROZEN: u32 = 1 << 1;
    pub const PIPE_BUSY: u32 = 1 << 5;
    pub const COMMAND_BUSY: u32 = 1 << 6;
    pub const READY: u32 = 1 << 7;
}
use dpc_status::*;

pub struct Rdp {
    start: u32,
    end: u32,
    current: u32,
    status: u32,
    /// The beginning of a command whose rest has not arrived yet.
    waiting: [u64; LONGEST],
    waiting_length: usize,
    /// When it is done with all commands so far.
    busy_until: u64,
    pub(crate) pipeline: Box<Pipeline>,
    /// The thread that draws, if one does.
    pub(crate) helper: Option<Helper>,
    /// The same one, while it is better to draw here.
    pub(crate) resting: Option<Helper>,
    pub(crate) judge: Judge,
    /// When the last frame was over, for the judge.
    pub(crate) frame_end: Option<Instant>,
}

impl Rdp {
    pub fn new() -> Self {
        Self {
            start: 0,
            end: 0,
            current: 0,
            status: READY,
            waiting: [0; LONGEST],
            waiting_length: 0,
            busy_until: 0,
            pipeline: Box::new(Pipeline::new()),
            helper: None,
            resting: None,
            judge: Judge::new(),
            frame_end: None,
        }
    }

    pub fn restart(&mut self) {
        let mut old = std::mem::replace(self, Self::new());
        (self.helper, self.resting) = (old.helper.take(), old.resting.take());
        self.judge = old.judge;
    }
}

impl Rdp {
    /// See `Console::mend_times`.
    pub fn mend(&mut self, now: u64) {
        self.busy_until = self.busy_until.min(now + 2 * MOST_WORK);
        for place in [&mut self.start, &mut self.end, &mut self.current] {
            *place &= 0x00FF_FFF8;
        }
    }
}

impl StateItem for Rdp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut waiting_length = self.waiting_length as u32;
        codec.field("waiting length", &mut waiting_length);
        self.waiting_length = (waiting_length as usize).min(LONGEST - 1);
        fields!(codec, self, start, end, current, status, waiting, busy_until);
        self.pipeline.sync(codec);
    }
}

/// 62.5 MHz against the 93.75 MHz of the CPU.
fn cpu_cycles(work: u64) -> u64 {
    work * 3 / 2
}

impl Console {
    /// Goes on with commands that were too much at once.
    pub(crate) fn go_on_drawing(&mut self) {
        if self.rdp.current < self.rdp.end {
            self.run_rdp(self.clock);
        }
    }

    fn run_rdp(&mut self, now: u64) {
        if self.rdp.status & FROZEN != 0 {
            return;
        }
        self.profile.enter(Unit::Rdp);
        let from_dmem = self.rdp.status & FROM_DMEM != 0;
        let mut work = 0;
        while self.rdp.current < self.rdp.end
            && self.rdp.busy_until.max(now) + cpu_cycles(work) <= now + MOST_WORK
        {
            let at = self.rdp.current;
            self.rdp.current += 8;
            let word = if from_dmem {
                let high = self.rsp.read_memory(at & 0xFF8);
                u64::from(high) << 32 | u64::from(self.rsp.read_memory(at & 0xFF8 | 4))
            } else {
                self.before_read(at);
                self.ram.read64(at)
            };
            let count = self.rdp.waiting_length;
            self.rdp.waiting[count] = word;
            self.rdp.waiting_length = count + 1;
            let length = length(self.rdp.waiting[0]);
            if count + 1 < length {
                continue;
            }
            self.rdp.waiting_length = 0;
            let Rdp {
                waiting,
                pipeline,
                helper,
                ..
            } = &mut self.rdp;
            let words = &waiting[..length];
            let is_last = if let Some(helper) = helper {
                let needs = helper.command(words, pipeline, &mut self.ram);
                work += needs.work;
                needs.is_last
            } else {
                let is_last = pipeline.command(words, &mut self.ram);
                work += std::mem::take(&mut pipeline.work);
                is_last
            };
            if is_last {
                self.finish_rdp_work(std::mem::take(&mut work), now);
                self.schedule(Event::Dp, self.rdp.busy_until);
            }
        }
        self.finish_rdp_work(work, now);
        self.profile
            .count_drawn(std::mem::take(&mut self.rdp.pipeline.drawn));
        self.profile.leave();
    }

    fn finish_rdp_work(&mut self, work: u64, now: u64) {
        let work = cpu_cycles(work);
        self.rdp.busy_until = self.rdp.busy_until.max(now) + work;
        self.profile.count_rdp_cycles(work);
        if self.times[Event::Dp as usize] != NEVER {
            self.schedule(Event::Dp, self.rdp.busy_until);
        }
    }

    pub(crate) fn read_dpc(&mut self, register: u32, now: u64) -> u32 {
        match register {
            0 => self.rdp.start,
            1 => self.rdp.end,
            2 => self.rdp.current,
            3 if self.rdp.busy_until > now => self.rdp.status | PIPE_BUSY | COMMAND_BUSY,
            3 => self.rdp.status,
            4 => (now * 2 / 3) as u32 & 0x00FF_FFFF,
            _ => 0,
        }
    }

    pub(crate) fn write_dpc(&mut self, register: u32, value: u32, now: u64) {
        match register {
            0 => {
                self.rdp.start = value & 0x00FF_FFF8;
                self.rdp.current = self.rdp.start;
                self.rdp.end = self.rdp.start;
            }
            1 => {
                self.rdp.end = value & 0x00FF_FFF8;
                self.run_rdp(now);
            }
            3 => {
                for (off, bit) in [(0, FROM_DMEM), (2, FROZEN)] {
                    match value >> off & 3 {
                        1 => self.rdp.status &= !bit,
                        2 => self.rdp.status |= bit,
                        _ => {}
                    }
                }
                if value & 1 << 2 != 0 {
                    self.run_rdp(now);
                }
            }
            _ => {}
        }
    }

    /// The game has dealt with the interrupt of the RDP.
    pub(crate) fn clear_dp_interrupt(&mut self) {
        self.mi_interrupts &= !interrupt::DP;
        self.next_event = 0;
    }
}
