//! Registers and exceptions of the R3000A.

use nostyra_core_kit::state_fields;

use crate::console::Console;

/// The register that writes to register 0 go to.
pub const NOWHERE: u8 = 32;

/// Numbers of exceptions, as in the cause register.
pub mod exception {
    pub const INTERRUPT: u32 = 0;
    pub const ADDRESS_LOAD: u32 = 4;
    pub const ADDRESS_STORE: u32 = 5;
    pub const BUS_FETCH: u32 = 6;
    pub const BUS_DATA: u32 = 7;
    pub const SYSCALL: u32 = 8;
    pub const BREAKPOINT: u32 = 9;
    pub const RESERVED: u32 = 10;
    pub const COPROCESSOR: u32 = 11;
    pub const OVERFLOW: u32 = 12;
}

/// Coprocessor 0 registers.
pub mod cop0 {
    pub const TARGET: usize = 6;
    pub const BAD_ADDRESS: usize = 8;
    pub const STATUS: usize = 12;
    pub const CAUSE: usize = 13;
    pub const EPC: usize = 14;
    pub const REVISION: usize = 15;
}

/// Status register bits.
pub mod status {
    pub const INTERRUPTS: u32 = 1;
    pub const ISOLATE_CACHE: u32 = 1 << 16;
    pub const BOOT_VECTORS: u32 = 1 << 22;
    pub const GTE: u32 = 1 << 30;
    /// The bits that can be written.
    pub const WRITABLE: u32 = 0xF24F_FF3F;
}

/// A loaded value on its way: the next instruction still sees the old one.
#[derive(Clone, Copy, Default)]
pub struct Pending {
    /// 0: none.
    pub register: u8,
    pub value: u32,
}
state_fields!(Pending: register, value);

impl Pending {
    pub fn new(register: u8, value: u32) -> Self {
        match register {
            0 => Self::default(),
            _ => Self { register, value },
        }
    }
}

pub struct Cpu {
    /// General registers; only the first 32 are real, see [`NOWHERE`].
    pub r: [u32; 64],
    pub hi: u32,
    pub lo: u32,
    pub pc: u32,
    pub pending: Pending,
    /// The program is in the slot of a jump to here. Only after long chains of jumps in the
    /// slots of jumps; `pending.register` is not 0 then.
    pub in_slot: bool,
    pub slot_next: u32,
    pub cop0: [u32; 16],
    /// When the last multiplication or division is done.
    pub hi_lo_ready: u64,
    /// When the GTE takes the next command.
    pub gte_ready: u64,
}

state_fields!(Cpu: hi, lo, pc, pending, in_slot, slot_next, cop0, hi_lo_ready, gte_ready);

impl Cpu {
    pub fn new() -> Self {
        let mut cop0 = [0; 16];
        cop0[cop0::REVISION] = 2;
        cop0[cop0::STATUS] = status::BOOT_VECTORS;
        Self {
            r: [0; 64],
            hi: 0,
            lo: 0,
            pc: 0xBFC0_0000,
            pending: Pending::default(),
            in_slot: false,
            slot_next: 0,
            cop0,
            hi_lo_ready: 0,
            gte_ready: 0,
        }
    }

    pub fn status(&self) -> u32 {
        self.cop0[cop0::STATUS]
    }

    pub fn read_cop0(&self, register: u8) -> u32 {
        match register {
            3 | 5..=9 | 11..=15 => self.cop0[usize::from(register)],
            _ => 0,
        }
    }

    pub fn write_cop0(&mut self, register: u8, value: u32) {
        let at = usize::from(register);
        match register {
            3 | 5 | 9 | 11 => self.cop0[at] = value,
            7 => self.cop0[at] = value & 0xFF80_F03F,
            12 => self.cop0[at] = value & status::WRITABLE,
            13 => self.cop0[at] = self.cop0[at] & !0x300 | value & 0x300,
            _ => {}
        }
    }

    /// RFE: takes back the interrupt and mode bits that the exception pushed.
    pub fn pop_status(&mut self) {
        let status = &mut self.cop0[cop0::STATUS];
        *status = *status & !0xF | *status >> 2 & 0xF;
    }

    /// Whether an interrupt is waiting that the program lets through.
    pub fn is_interrupted(&self) -> bool {
        self.status() & status::INTERRUPTS != 0
            && self.status() & self.cop0[cop0::CAUSE] & 0xFF00 != 0
    }
}

/// Where an exception happened.
#[derive(Clone, Copy)]
pub struct Place {
    pub pc: u32,
    /// In the slot behind a jump; where the program goes on after it.
    pub jump: Option<Jump>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Jump {
    pub next: u32,
    pub taken: bool,
}

impl Console {
    /// Goes to the exception handler. `code` is the exception's number, and for a missing
    /// coprocessor its number from bit 28 on.
    pub(crate) fn raise(&mut self, code: u32, place: Place) {
        let cop0 = &mut self.cpu.cop0;
        let mut cause = cop0[cop0::CAUSE] & 0xFF00 | (code & 0x1F) << 2 | code & 0x3000_0000;
        cop0[cop0::EPC] = place.pc;
        if let Some(jump) = place.jump {
            cause |= 1 << 31 | u32::from(jump.taken) << 30;
            cop0[cop0::EPC] = place.pc.wrapping_sub(4);
            cop0[cop0::TARGET] = jump.next;
        }
        cop0[cop0::CAUSE] = cause;
        let status = &mut cop0[cop0::STATUS];
        self.cpu.pc = if *status & status::BOOT_VECTORS != 0 {
            0xBFC0_0180
        } else {
            0x8000_0080
        };
        *status = *status & !0x3F | *status << 2 & 0x3F;
    }
}

/// Signed division as the hardware does it, also by zero: (quotient, remainder).
pub fn divide_signed(a: u32, b: u32) -> (u32, u32) {
    let (a, b) = (a as i32, b as i32);
    if b == 0 {
        (if a < 0 { 1 } else { u32::MAX }, a as u32)
    } else {
        (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
    }
}

pub fn divide_unsigned(a: u32, b: u32) -> (u32, u32) {
    match (a.checked_div(b), a.checked_rem(b)) {
        (Some(quotient), Some(remainder)) => (quotient, remainder),
        _ => (u32::MAX, a),
    }
}

/// How long a multiplication takes; it depends on the size of the first factor.
pub fn multiply_time(a: u32, signed: bool) -> u64 {
    let size = if signed && a >> 31 != 0 { !a } else { a };
    match size {
        0..=0x7FF => 6,
        0x800..=0xF_FFFF => 9,
        _ => 13,
    }
}

pub const DIVIDE_TIME: u64 = 36;
