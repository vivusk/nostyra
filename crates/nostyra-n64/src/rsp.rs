//! The RSP: its run loop, and how the rest of the machine reaches it.
//!
//! It runs the microcode of the game itself. It works in slices behind the CPU, whose ends
//! depend on the emulated clock only.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console, CPU_CLOCK};
use crate::memory::RAM;
use crate::rsp_core::{Core, NO_JUMP};
use crate::rsp_op::{Kind, Op};
use crate::rsp_program::Program;
use crate::save_state::fields;

pub struct Rsp {
    pub core: Core,
    program: Program,
    /// The next instruction and the one behind it, as indices.
    next: u32,
    after: u32,
    /// When all copies that were started would be done.
    copies_until: u64,
    /// How far it has come. One cycle of the CPU is 2 here, one of its own 3.
    time: u64,
}

pub mod sp_status {
    pub const HALTED: u32 = 1;
    pub const BROKE: u32 = 1 << 1;
    pub const INTERRUPT_ON_BREAK: u32 = 1 << 6;
}
use sp_status::*;

/// How far copies may fall behind, in cycles of the CPU. Programs wait for a copy before they
/// start the one after the next, so that they never get so far.
const MOST_COPYING: u64 = 1_000_000;

/// Why the run loop stopped.
enum Stop {
    Time,
    /// BREAK, or an access to COP0 that reaches the rest of the machine.
    Machine(Op),
}

impl Rsp {
    pub fn new() -> Self {
        Self {
            core: Core::new(),
            program: Program::new(),
            next: 0,
            after: 1,
            copies_until: 0,
            time: 0,
        }
    }

    /// The registers as the loader of the 6105 leaves them. It runs a program here that is
    /// made of what the PIF left behind, which we do not have. Both Zelda games look for its
    /// results (the first lines of their microcode name the values), and from time to time
    /// make the RDP draw garbage over the program if they are not there.
    pub fn leave_as_6105(&mut self) {
        self.core.r[4] = 0x03A0_4820;
        self.core.r[5] = 0x0004_C000;
        self.core.r[6] = 0x2529_0004;
        self.core.r[11] = 0x0000_03D8;
        self.core.vector.v[13][0] = 0x1234;
    }

    pub fn is_halted(&self) -> bool {
        self.core.status & HALTED != 0
    }

    pub fn pc(&self) -> u32 {
        self.next * 4
    }

    pub fn set_pc(&mut self, value: u32) {
        self.next = value >> 2 & 0x3FF;
        self.after = (self.next + 1) & 0x3FF;
    }

    pub fn read_memory(&self, at: u32) -> u32 {
        let memory = if at & 0x1000 == 0 {
            &self.core.dmem
        } else {
            &self.program.memory
        };
        let at = at as usize & 0xFFC;
        u32::from_be_bytes(std::array::from_fn(|n| memory[at + n]))
    }

    pub fn write_memory(&mut self, at: u32, value: u32) {
        let place = at as usize & 0xFFC;
        if at & 0x1000 == 0 {
            self.core.dmem[place..place + 4].copy_from_slice(&value.to_be_bytes());
        } else {
            self.program.memory[place..place + 4].copy_from_slice(&value.to_be_bytes());
            self.program.is_written(place, 4);
        }
    }

    /// Runs whole blocks until `end` (in the unit of `time`) is reached. Returns with the
    /// instruction that stopped it behind it.
    fn run(&mut self, end: u64, count: &mut u64) -> Stop {
        let budget = end.saturating_sub(self.time).div_ceil(3);
        let (core, program) = (&mut self.core, self.program.version());
        let (mut cycles, mut instructions) = (0u64, 0u64);
        let (mut next, mut after) = (self.next & 0x3FF, self.after & 0x3FF);
        let stop = loop {
            if cycles >= budget {
                break Stop::Time;
            }
            let in_slot = after != (next + 1) & 0x3FF;
            let block = if in_slot {
                program.slot(next as usize)
            } else {
                program.block(next as usize)
            };
            cycles += u64::from(block.cost);
            instructions += u64::from(block.length);
            let ops = program.ops(next as usize, block);
            let target = core.run(ops);
            let behind = if in_slot {
                after
            } else {
                (next + u32::from(block.length)) & 0x3FF
            };
            let goes_on_at = if target == NO_JUMP { behind } else { target };
            if block.has_slot {
                next = goes_on_at;
                after = (next + 1) & 0x3FF;
            } else {
                next = behind;
                after = if target == NO_JUMP {
                    (next + 1) & 0x3FF
                } else {
                    target
                };
            }
            if block.stops {
                break Stop::Machine(ops[ops.len() - 1]);
            }
        };
        (self.next, self.after) = (next, after);
        self.time += cycles * 3;
        *count += instructions;
        stop
    }
}

impl Console {
    /// Runs the RSP up to a time of the CPU.
    pub(crate) fn run_rsp_until(&mut self, now: u64) {
        let end = now * 2;
        let mut count = 0;
        while !self.rsp.is_halted() && self.rsp.time < end {
            match self.rsp.run(end, &mut count) {
                Stop::Time => {}
                Stop::Machine(op) => self.do_for_rsp(op),
            }
        }
        self.profile.count_rsp(count);
    }

    /// An instruction of the RSP that it cannot do alone.
    fn do_for_rsp(&mut self, op: Op) {
        let time = self.rsp.time / 2;
        let core = &mut self.rsp.core;
        match op.kind {
            Kind::MoveToCop0 => {
                let value = core.r[usize::from(op.b & 31)];
                if op.a < 8 {
                    self.write_sp(op.a.into(), value, time);
                    self.rsp.time += self.copies_behind(time) * 2;
                } else {
                    self.write_dpc(u32::from(op.a) - 8, value, time);
                }
            }
            Kind::MoveFromCop0 => {
                let value = self.read_dpc(u32::from(op.a) - 8, time);
                self.rsp.core.r[usize::from(op.c & 63)] = value;
            }
            _ => {
                core.status |= HALTED | BROKE;
                if core.status & INTERRUPT_ON_BREAK != 0 {
                    self.interrupt(interrupt::SP);
                }
            }
        }
    }

    pub(crate) fn read_sp(&mut self, register: u32) -> u32 {
        self.rsp.core.read_register(register as u8)
    }

    pub(crate) fn write_sp(&mut self, register: u32, value: u32, now: u64) {
        match register {
            2 | 3 => {
                let bytes = self.copy_rsp_memory(value, register == 2);
                // Eight bytes per cycle of the RCP.
                self.rsp.copies_until = self.rsp.copies_until.max(now) + bytes * 3 / 16 + 1;
            }
            4 => self.write_sp_status(value, now),
            _ => self.rsp.core.write_register(register as u8, value),
        }
    }

    fn write_sp_status(&mut self, value: u32, now: u64) {
        let was_halted = self.rsp.is_halted();
        let status = &mut self.rsp.core.status;
        if value & 1 << 2 != 0 {
            *status &= !BROKE;
        }
        // Pairs of bits that switch something off and on; both together do nothing.
        let mut pair = |off: u32, bit: u32| match value >> off & 3 {
            1 => *status &= !bit,
            2 => *status |= bit,
            _ => {}
        };
        pair(0, HALTED);
        pair(5, 1 << 5);
        pair(7, INTERRUPT_ON_BREAK);
        for signal in 0..8 {
            pair(9 + 2 * signal, 1 << (7 + signal));
        }
        match value >> 3 & 3 {
            1 => self.mi_interrupts &= !interrupt::SP,
            2 => self.mi_interrupts |= interrupt::SP,
            _ => {}
        }
        self.next_event = 0;
        if was_halted && !self.rsp.is_halted() {
            self.rsp.time = now * 2;
            self.schedule(crate::console::Event::Rsp, now + 100);
        }
    }

    /// How long a processor has to wait that starts copies all the time.
    pub(crate) fn copies_behind(&self, now: u64) -> u64 {
        self.rsp.copies_until.saturating_sub(now + MOST_COPYING)
    }

    /// Copies rows between RAM and the memories of the RSP. Returns how many bytes.
    fn copy_rsp_memory(&mut self, value: u32, to_rsp: bool) -> u64 {
        let row = ((value & 0xFF8) + 8) as usize;
        let rows = (value >> 12 & 0xFF) + 1;
        let skip = (value >> 20 & 0xFF8) as usize;
        let mut ram = self.rsp.core.dma_ram as usize;
        let bank = self.rsp.core.dma_memory & 0x1000;
        let mut place = self.rsp.core.dma_memory as usize & 0xFF8;
        for _ in 0..rows {
            let mut left = row;
            while left > 0 {
                // Up to the end of the memory, where it begins anew.
                let count = left.min(4096 - place);
                let is_there = ram + count <= RAM;
                if is_there && to_rsp {
                    self.before_reading(ram, count);
                } else if is_there {
                    self.before_writing(ram, count);
                }
                let memory = if bank == 0 {
                    &mut self.rsp.core.dmem
                } else {
                    &mut self.rsp.program.memory
                };
                let inside = memory[place..place + count]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut();
                if is_there {
                    let outside = &mut self.ram.bytes[ram..ram + count];
                    // The two differ in the order of the bytes in a word.
                    for (inside, outside) in inside.zip(outside.as_chunks_mut::<4>().0) {
                        let (from, to) = if to_rsp {
                            (outside, inside)
                        } else {
                            (inside, outside)
                        };
                        let word = [from[3], from[2], from[1], from[0]];
                        to.copy_from_slice(&word);
                    }
                } else if to_rsp {
                    inside.for_each(|word| word.fill(0));
                }
                if to_rsp && bank != 0 {
                    self.rsp.program.is_written(place, count);
                }
                ram += count;
                place = (place + count) & 0xFFF;
                left -= count;
            }
            ram += skip;
        }
        self.rsp.core.dma_ram = ram as u32 & 0x00FF_FFF8;
        self.rsp.core.dma_memory = bank | place as u32;
        row as u64 * u64::from(rows)
    }
}

impl Rsp {
    /// Times that no machine can have would keep it busy for ever.
    pub fn mend(&mut self, now: u64) {
        self.copies_until = self.copies_until.min(now + 2 * MOST_COPYING);
        if !self.is_halted() {
            self.time = self
                .time
                .clamp(now.saturating_sub(MOST_COPYING) * 2, (now + CPU_CLOCK) * 2);
        }
    }
}

impl StateItem for Rsp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let Self { core, program, .. } = self;
        codec.field("dmem", &mut core.dmem);
        codec.field("imem", &mut program.memory);
        fields!(codec, core, r, vector);
        fields!(codec, self, next, after);
        let core = &mut self.core;
        fields!(codec, core, status, semaphore, dma_memory, dma_ram);
        fields!(codec, self, copies_until, time);
        if codec.is_loading() {
            self.next &= 0x3FF;
            self.after &= 0x3FF;
            self.program.is_written(0, 4096);
        }
    }
}
