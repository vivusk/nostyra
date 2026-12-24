//! The BIOS, without a BIOS.
//!
//! Its functions are written anew from the hardware documentation. The processor still goes
//! through the BIOS' addresses: at each address below that has a meaning, [`bios_call`] does
//! what the real code there would do, on the same registers and stacks. A long function
//! works in pieces and keeps its progress in registers, so interrupts and sound come through
//! as on the console, and save states need nothing extra.

use crate::bios_math::{arc_tangent, arc_tangent_2, divide, note_frequency, square_root};
use crate::code::Op;
use crate::console::Console;
use crate::cpu::{Time, IRQ, IRQ_OFF, SUPERVISOR, SYSTEM};
use crate::memory::{EWRAM, IWRAM, OAM, PALETTE, ROM, VRAM};
use crate::ops_flow::restore_and_jump;

const SWI: u32 = 0x08;
const INTERRUPT: u32 = 0x18;
const INTERRUPT_END: u32 = 0x138;
const SWI_END: u32 = 0x170;
/// Not in the real one: a function that returns at once.
const NOTHING: u32 = 0x180;
/// Not in the real one: where each function works, four bytes apart.
const FUNCTIONS: u32 = 0x1000;
/// The second part of functions that prepare something first.
pub const SECOND_PART: u32 = 0x1400;

/// Where programs put the address of their interrupt handler, and note seen interrupts.
const HANDLER: u32 = 0x03FF_FFFC;
const SEEN: u32 = 0x03FF_FFF8;

/// What is on the BIOS' bus at various times.
const LATCH_START: u32 = 0xE129_F000;
const LATCH_SWI: u32 = 0xE3A0_2004;
const LATCH_INTERRUPT: u32 = 0xE25E_F004;
const LATCH_AFTER_INTERRUPT: u32 = 0xE55E_C002;

/// Clocks for entering and leaving a function.
const ENTER: u64 = 30;
const LEAVE: u64 = 23;

impl Console {
    /// The state in which the BIOS starts a game.
    pub(crate) fn start_up(&mut self, clock: u64) {
        self.time = Time {
            clock,
            ready: clock,
        };
        self.cpu.mode = SYSTEM;
        for (mode, stack) in [(SUPERVISOR, 0x0300_7FE0), (IRQ, 0x0300_7FA0)] {
            self.cpu.set_mode(mode);
            self.cpu.r[13] = stack;
        }
        self.cpu.set_mode(SYSTEM);
        self.cpu.r[13] = 0x0300_7F00;
        self.cpu.r[14] = 0x0800_0000;
        self.cpu.thumb = false;
        self.post_flag = 1;
        self.bios_latch = LATCH_START;
        self.ppu.start_up(self.time.clock);
        self.set_wait_states();
        self.enter(0x0800_0000);
        self.choose_fetch();
        self.show_gpio();
        self.schedule_video();
        self.reschedule();
    }

    fn push(&mut self, value: u32) {
        self.cpu.r[13] = self.cpu.r[13].wrapping_sub(4);
        self.write32(self.cpu.r[13], value, self.time.clock);
    }

    fn pop(&mut self) -> u32 {
        let value = self.read32(self.cpu.r[13], self.time.clock);
        self.cpu.r[13] = self.cpu.r[13].wrapping_add(4);
        value
    }

    /// Continues inside the BIOS.
    pub(crate) fn go_on_at(&mut self, address: u32, time: Time) -> Time {
        self.enter(address);
        time
    }
}

pub fn bios_call(m: &mut Console, op: Op, mut time: Time) -> Time {
    match op.imm() {
        SWI => call_function(m, time),
        INTERRUPT => {
            m.bios_latch = LATCH_INTERRUPT;
            for register in [14, 12, 3, 2, 1, 0] {
                let value = m.cpu.r[register];
                m.push(value);
            }
            m.cpu.r[0] = 0x0400_0000;
            m.cpu.r[14] = INTERRUPT_END;
            let handler = m.read32(HANDLER, time.clock);
            time.clock += 17;
            m.jump_exchange(handler & !1, time)
        }
        INTERRUPT_END => {
            for register in [0, 1, 2, 3, 12, 14] {
                m.cpu.r[register] = m.pop();
            }
            m.bios_latch = LATCH_AFTER_INTERRUPT;
            time.clock += 7;
            restore_and_jump(m, m.cpu.r[14].wrapping_sub(4), time)
        }
        SWI_END => {
            m.cpu.r[2] = m.pop();
            m.cpu.r[14] = m.pop();
            m.cpu.set_mode(SUPERVISOR);
            m.cpu.irq_off = true;
            let status = m.pop();
            m.cpu.set_spsr(status);
            for register in [11, 12, 14] {
                m.cpu.r[register] = m.pop();
            }
            m.bios_latch = LATCH_SWI;
            time.clock += LEAVE;
            restore_and_jump(m, m.cpu.r[14], time)
        }
        NOTHING => m.jump_exchange(m.cpu.r[14], time),
        address @ FUNCTIONS.. => crate::bios_functions::run(m, address, time),
        // The exceptions that games do not use end up here.
        _ => {
            time.clock += 16;
            m.halted = true;
            m.attention();
            m.go_on_at(op.imm(), time)
        }
    }
}

/// Short functions are done right away. For the others the stack gets what the real BIOS
/// puts there, and the processor changes to system mode, in which interrupts can happen.
fn call_function(m: &mut Console, mut time: Time) -> Time {
    let from = m.cpu.r[14];
    let number = m.read8(from.wrapping_sub(2), time.clock);
    m.bios_latch = LATCH_SWI;
    let [r0, r1] = [m.cpu.r[0], m.cpu.r[1]];
    let cycles = match number {
        0x02 => {
            m.halted = true;
            m.attention();
            Some(4)
        }
        0x06 | 0x07 => {
            let (a, b) = if number == 6 { (r0, r1) } else { (r1, r0) };
            let (result, cycles) = divide(a as i32, b as i32);
            m.cpu.r[0] = result[0];
            m.cpu.r[1] = result[1];
            m.cpu.r[3] = result[2];
            Some(cycles)
        }
        0x08 => {
            m.cpu.r[0] = square_root(r0);
            Some(200)
        }
        0x09 => {
            m.cpu.r[0] = arc_tangent(r0 as i32) as u32;
            Some(45)
        }
        0x0A => {
            m.cpu.r[0] = arc_tangent_2(r0 as i32, r1 as i32);
            Some(140)
        }
        0x0D => {
            m.cpu.r[0] = 0xBAAE_187F;
            Some(20_000)
        }
        0x19 => {
            m.sound.set_bias(if r0 != 0 { 0x200 } else { 0 });
            Some(1000)
        }
        0x1F => {
            let frequency = m.read32(r0.wrapping_add(4), time.clock);
            m.cpu.r[0] = note_frequency(frequency, r1, m.cpu.r[2]);
            Some(60)
        }
        // No other console on the cable.
        0x25 => {
            m.cpu.r[0] = 1;
            Some(100)
        }
        // Pointers to 36 functions of the BIOS' sound driver. There is none here, and its
        // other calls do nothing: a game that plays by it is silent, but goes on.
        0x2A => {
            for i in 0..36 {
                m.write32(r0.wrapping_add(4 * i), NOTHING | 1, time.clock);
            }
            Some(400)
        }
        _ => None,
    };
    if let Some(cycles) = cycles {
        time.clock += ENTER + cycles + LEAVE;
        return restore_and_jump(m, from, time);
    }
    let status = m.cpu.spsr();
    for register in [14, 12, 11] {
        let value = m.cpu.r[register];
        m.push(value);
    }
    m.push(status);
    m.cpu.set_mode(SYSTEM);
    m.cpu.irq_off = status & IRQ_OFF != 0;
    m.push(m.cpu.r[14]);
    m.push(m.cpu.r[2]);
    m.cpu.r[14] = SWI_END;
    time.clock += ENTER;
    m.attention();
    m.go_on_at(FUNCTIONS + 4 * u32::from(number), time)
}

/// SWI 0: starts the game again, or a program in RAM.
pub fn soft_reset(m: &mut Console, time: Time) -> Time {
    let in_ram = m.read8(0x0300_7FFA, time.clock) != 0;
    m.memory[IWRAM + 0x7E00..IWRAM + 0x8000].fill(0);
    m.code.clear();
    m.cpu = crate::cpu::Cpu {
        mode: SYSTEM,
        ..Default::default()
    };
    for (mode, stack) in [
        (SUPERVISOR, 0x0300_7FE0),
        (IRQ, 0x0300_7FA0),
        (SYSTEM, 0x0300_7F00),
    ] {
        m.cpu.set_mode(mode);
        m.cpu.r[13] = stack;
    }
    m.attention();
    m.enter(if in_ram { 0x0200_0000 } else { 0x0800_0000 });
    m.choose_fetch();
    m.jump(if in_ram { 0x0200_0000 } else { 0x0800_0000 }, time)
}

/// SWI 1: clears the memories chosen in R0.
pub fn reset_memory(m: &mut Console, mut time: Time) -> Time {
    let flags = m.cpu.r[0];
    let clock = time.clock;
    m.write_io(0, 0x80, clock);
    let blocks = [
        (0, EWRAM..VRAM),
        // The BIOS keeps its stacks.
        (1, IWRAM..IWRAM + 0x7E00),
        (2, PALETTE..OAM),
        (3, VRAM..PALETTE),
        (4, OAM..ROM),
    ];
    for (bit, block) in blocks {
        if flags >> bit & 1 != 0 {
            time.clock += block.len() as u64 / 2;
            if block.start < VRAM {
                m.memory[block].fill(0);
            } else {
                for at in block.step_by(4) {
                    m.write_video(at, [0; 4], clock);
                }
            }
        }
    }
    if flags & 3 != 0 {
        m.code.clear();
        m.enter(FUNCTIONS + 4);
    }
    if flags >> 5 & 1 != 0 {
        for register in (0x120..=0x12A).step_by(2) {
            m.write_io(register, 0, clock);
        }
        m.write_io(0x134, 0x8000, clock);
    }
    if flags >> 6 & 1 != 0 {
        for register in (0x60..0xA8).step_by(2) {
            let value = if register == 0x88 { 0x200 } else { 0 };
            m.write_io(register, value, clock);
        }
    }
    if flags >> 7 & 1 != 0 {
        for register in (0x04..=0x54).step_by(2) {
            // Not rotated, not scaled.
            let value = if matches!(register, 0x20 | 0x26 | 0x30 | 0x36) {
                0x100
            } else {
                0
            };
            m.write_io(register, value, clock);
        }
        for register in (0xB0..=0xDE).chain(0x100..=0x10E).step_by(2) {
            m.write_io(register, 0, clock);
        }
        for register in [0x200, 0x204, 0x208] {
            m.write_io(register, 0, clock);
        }
        m.write_io(0x202, 0xFFFF, clock);
    }
    finish(m, time)
}

/// Back to the common end of all functions.
pub fn finish(m: &mut Console, time: Time) -> Time {
    m.attention();
    m.go_on_at(SWI_END, time)
}

/// SWI 4 and 5: sleeps until one of the interrupts in R1 was seen by the game's handler.
/// With R0 set, only new ones count.
pub fn wait_for_interrupt(m: &mut Console, first: bool, mut time: Time) -> Time {
    let seen = m.read16(SEEN, time.clock);
    let wanted = seen & m.cpu.r[1] as u16;
    if wanted != 0 {
        m.write16(SEEN, seen & !wanted, time.clock);
    }
    m.irq.master = true;
    m.update_interrupts(time.clock);
    time.clock += 20;
    if wanted != 0 && !(first && m.cpu.r[0] != 0) {
        return finish(m, time);
    }
    m.halted = true;
    m.go_on_at(SECOND_PART + 4 * 4, time)
}
