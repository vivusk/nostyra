//! Our own replacement for both BIOS chips.
//!
//! The code that an interrupt runs through is a small program of our own, because games
//! rely on what it does to the stack. The functions behind SWI are done in Rust.

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::memory::{Memory, BIOS7, BIOS9, DTCM};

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
    }
}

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
            3 => cycles = u64::from(r[0].min(1 << 24)) * 4,
            4 => self.wait_for_interrupt::<SIDE>(r[0] != 0, r[1]),
            5 => self.wait_for_interrupt::<SIDE>(true, line::VBLANK),
            6 => self.halt(SIDE),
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
            _ => {}
        }
        self.cores[SIDE].clock += cycles << SIDE;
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
        // The next time it is IntrWait, whichever it was.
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
