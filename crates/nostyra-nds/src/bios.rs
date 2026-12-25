//! Our own replacement for both BIOS chips.
//!
//! The code that an interrupt runs through is a small program of our own, because games
//! rely on what it does to the stack. The functions behind SWI are done in Rust.

use crate::console::{Console, ARM7, ARM9};
use crate::cpu::{IRQ, SUPERVISOR, SYSTEM};
use crate::interrupts::line;
use crate::memory::{Memory, BIOS7, BIOS9, DTCM, MAIN, MARK_BITS, WORK7};

/// Where the interrupt code lies, from the vectors on.
const HANDLER: usize = 0x40;

/// Saves what a function may change, calls the game's handler and goes back.
const HANDLER9: [u32; 9] = [
    0xE92D_500F, // stmfd sp!, {r0-r3, r12, lr}
    0xEE19_0F11, // mrc p15, 0, r0, c9, c1, 0
    0xE1A0_0620, // mov r0, r0, lsr #12
    0xE1A0_0600, // mov r0, r0, lsl #12
    0xE280_0901, // add r0, r0, #0x4000
    0xE28F_E000, // add lr, pc, #0
    0xE510_F004, // ldr pc, [r0, #-4]
    0xE8BD_500F, // ldmfd sp!, {r0-r3, r12, lr}
    0xE25E_F004, // subs pc, lr, #4
];
const HANDLER7: [u32; 6] = [
    0xE92D_500F, // stmfd sp!, {r0-r3, r12, lr}
    0xE3A0_0301, // mov r0, #0x04000000
    0xE28F_E000, // add lr, pc, #0
    0xE510_F004, // ldr pc, [r0, #-4]
    0xE8BD_500F, // ldmfd sp!, {r0-r3, r12, lr}
    0xE25E_F004, // subs pc, lr, #4
];

/// VBlankIntrWait. An interrupt can come while it waits, and then only the SWI runs again:
/// that must not forget the interrupts seen so far, which the first call has to do.
const WAIT_AT: usize = 0x80;
const WAIT: [u32; 2] = [
    0xEF04_0000, // swi #4 << 16
    0xEA00_0000 | ((WAY_BACK as usize - WAIT_AT - 12) / 4) as u32,
];

/// The address of a processor's exception vectors.
pub const fn vectors(side: usize) -> u32 {
    if side == ARM9 {
        0xFFFF_0000
    } else {
        0
    }
}

pub fn install(memory: &mut Memory) {
    let programs: [(usize, &[u32]); 2] = [(BIOS9, &HANDLER9), (BIOS7, &HANDLER7)];
    for (place, handler) in programs {
        // Every other exception stays where it is.
        for vector in 0..8 {
            memory.set(place + 4 * vector, 0xEAFF_FFFEu32.to_le_bytes());
        }
        let jump = 0xEA00_0000 | ((HANDLER - 0x18 - 8) / 4) as u32;
        memory.set(place + 0x18, jump.to_le_bytes());
        for (i, opcode) in handler.iter().enumerate() {
            memory.set(place + HANDLER + 4 * i, opcode.to_le_bytes());
        }
        for (i, opcode) in WAIT.iter().enumerate() {
            memory.set(place + WAIT_AT + 4 * i, opcode.to_le_bytes());
        }
        let first = place + CALLBACKS_AT;
        memory.bytes[first..first + CALLBACKS.len()].copy_from_slice(CALLBACKS);
    }
}

/// The functions that call the game's own to get their input, in ARM code: three jumps, one
/// per function, and the way back.
const CALLBACKS: &[u8] = include_bytes!("../bios/callbacks.bin");
const CALLBACKS_AT: usize = 0x100;
const WAY_BACK: u32 = CALLBACKS_AT as u32 + 12;

/// Addresses in the BIOS at which Rust takes over.
pub fn service_at(_side: usize, _address: u32) -> Option<u32> {
    None
}

impl Console {
    pub(crate) fn bios_service<const SIDE: usize>(&mut self, _service: u32) {}

    /// SWI. `next` is the address after it.
    pub(crate) fn software_interrupt<const SIDE: usize>(&mut self, number: u32, next: u32) {
        self.cores[SIDE].pc = next;
        let r: [u32; 4] = std::array::from_fn(|i| self.cores[SIDE].cpu.r[i]);
        let mut cycles = 20;
        match number {
            0 => self.soft_reset(SIDE),
            3 => cycles = u64::from(r[0].min(1 << 24)) * 4,
            4 => self.wait_for_interrupt::<SIDE>(r[0] != 0, r[1]),
            5 => {
                self.cores[SIDE].cpu.r[..2].copy_from_slice(&[1, line::VBLANK]);
                self.call_program::<SIDE>(WAIT_AT);
            }
            7 if SIDE == ARM7 => self.sleep(),
            6 | 7 => self.halt(SIDE),
            8 if SIDE == ARM7 => {
                let level = if r[0] != 0 { 0x200 } else { 0 };
                let now = self.cores[SIDE].clock;
                self.write_io(ARM7, 0x0400_0504, level, 0x3FF, now);
            }
            9 => {
                let (a, b) = (r[0] as i32, r[1] as i32);
                if b != 0 {
                    let quotient = a.wrapping_div(b);
                    let cpu = &mut self.cores[SIDE].cpu;
                    cpu.r[0] = quotient as u32;
                    cpu.r[1] = a.wrapping_rem(b) as u32;
                    cpu.r[3] = quotient.unsigned_abs();
                }
                cycles = 80;
            }
            0xB => cycles = self.cpu_set::<SIDE>(r, false),
            0xC => cycles = self.cpu_set::<SIDE>(r, true),
            0xD => {
                self.cores[SIDE].cpu.r[0] = r[0].isqrt();
                cycles = 200;
            }
            // No debugging console with twice the memory.
            0xF => self.cores[SIDE].cpu.r[0] = 0,
            0x12 => self.call_program::<SIDE>(CALLBACKS_AT),
            0x13 => self.call_program::<SIDE>(CALLBACKS_AT + 8),
            0x15 => self.call_program::<SIDE>(CALLBACKS_AT + 4),
            0x1A..=0x1C if SIDE == ARM7 => {
                self.cores[SIDE].cpu.r[0] = Self::look_up(number, r[0]);
            }
            0x1F if SIDE == ARM7 => self.power_down(self.cores[SIDE].cpu.r[2] >> 6 & 3),
            _ => cycles = self.unpack::<SIDE>(number, r).unwrap_or(cycles),
        }
        self.cores[SIDE].clock += cycles << SIDE;
    }

    /// Goes on at this place in the BIOS, which comes back to the game over [`WAY_BACK`].
    fn call_program<const SIDE: usize>(&mut self, place: usize) {
        let core = &mut self.cores[SIDE];
        let stack = core.cpu.r[13].wrapping_sub(8);
        let back = [core.pc | u32::from(core.cpu.thumb), core.cpu.r[14]];
        core.cpu.r[13] = stack;
        core.cpu.r[14] = vectors(SIDE) + WAY_BACK;
        core.cpu.thumb = false;
        core.pc = vectors(SIDE) + place as u32;
        core.code.leave_page();
        for (i, value) in back.into_iter().enumerate() {
            let address = stack.wrapping_add(4 * i as u32) & !3;
            self.store_any::<SIDE, 4>(address, value.to_le_bytes(), 0);
        }
    }

    /// Starts this processor's program again.
    fn soft_reset(&mut self, side: usize) {
        let (place, stacks) = if side == ARM9 {
            (DTCM + 0x3E00, [0x0080_3FA0, 0x0080_3FC0, 0x0080_3EC0])
        } else {
            (WORK7 + 0xFE00, [0x0380_FFB0, 0x0380_FFDC, 0x0380_FF00])
        };
        self.memory.bytes[place..place + 0x200].fill(0);
        for part in (place..place + 0x200).step_by(1 << MARK_BITS) {
            self.changed(part, 1 << MARK_BITS);
        }
        let header = MAIN + 0x3F_FE00;
        let entry = self.memory.word(header + 0x24 + 0x10 * side);
        let core = &mut self.cores[side];
        for (mode, stack) in [IRQ, SUPERVISOR, SYSTEM].into_iter().zip(stacks) {
            core.cpu.set_mode(mode);
            core.cpu.r[..15].fill(0);
            core.cpu.r[13] = stack;
        }
        core.cpu.r[14] = entry;
        core.cpu.thumb = entry & 1 != 0;
        core.pc = entry & !1;
        core.code.leave_page();
    }

    /// Sleeps until the game's interrupt handler has noted one of the wanted interrupts.
    /// While it has not, the SWI runs again after every interrupt.
    fn wait_for_interrupt<const SIDE: usize>(&mut self, discards: bool, wanted: u32) {
        let place = if SIDE == ARM9 {
            DTCM + 0x3FF8
        } else {
            self.memory.place(ARM7, 0x0380_FFF8).unwrap_or(0)
        };
        self.cores[SIDE].interrupts.master = true;
        let seen = self.memory.word(place);
        if seen & wanted != 0 {
            self.memory.set(place, (seen & !wanted).to_le_bytes());
            self.changed(place, 4);
            if !discards {
                return;
            }
        }
        let core = &mut self.cores[SIDE];
        core.cpu.r[0] = 0;
        core.cpu.r[1] = wanted;
        // The next time it only looks.
        core.pc = if core.cpu.thumb {
            core.pc.wrapping_sub(2)
        } else {
            core.pc.wrapping_sub(4)
        };
        self.halt(SIDE);
    }

    /// CpuSet and CpuFastSet.
    fn cpu_set<const SIDE: usize>(&mut self, r: [u32; 4], fast: bool) -> u64 {
        let [mut from, mut to, control, _] = r;
        let count = control & 0x1F_FFFF;
        let words = fast || control >> 26 & 1 != 0;
        let fills = control >> 24 & 1 != 0;
        let count = if fast { (count + 7) & !7 } else { count };
        let now = self.cores[SIDE].clock;
        let size = if words { 4 } else { 2 };
        for _ in 0..count {
            if words {
                let (value, _) = self.load_any::<SIDE, 4>(from & !3, now);
                self.store_any::<SIDE, 4>(to & !3, value, now);
            } else {
                let (value, _) = self.load_any::<SIDE, 2>(from & !1, now);
                self.store_any::<SIDE, 2>(to & !1, value, now);
            }
            if !fills {
                from = from.wrapping_add(size);
            }
            to = to.wrapping_add(size);
        }
        u64::from(count) * 6
    }
}
