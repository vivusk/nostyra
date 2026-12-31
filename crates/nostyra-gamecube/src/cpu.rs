//! Registers of the Gekko, a PowerPC 750 with paired singles.

/// Bits of a condition field.
pub const LT: u8 = 8;
pub const GT: u8 = 4;
pub const EQ: u8 = 2;
pub const SO: u8 = 1;

pub mod msr {
    pub const EE: u32 = 0x8000;
    pub const FP: u32 = 0x2000;
    pub const IP: u32 = 0x0040;
    pub const IR: u32 = 0x0020;
    pub const DR: u32 = 0x0010;
    pub const RI: u32 = 0x0002;
    /// What an interrupt leaves of it: ILE, ME and IP.
    pub const KEPT: u32 = 0x0001_1040;
    /// What goes into SRR1 and comes back from there.
    pub const SAVED: u32 = 0x87C0_FFFF;
}

pub mod vector {
    pub const DSI: u32 = 0x300;
    pub const EXTERNAL: u32 = 0x500;
    pub const PROGRAM: u32 = 0x700;
    pub const FP_UNAVAILABLE: u32 = 0x800;
    pub const DECREMENTER: u32 = 0x900;
    pub const SYSCALL: u32 = 0xC00;
}

/// `repr(C)`: translated code finds the fields by their offsets.
#[repr(C, align(16))]
#[derive(Clone)]
pub struct Cpu {
    /// First, where the interpreter reaches it with the shortest code.
    pub gpr: [u32; 32],
    pub ps: [[f64; 2]; 32],
    /// One condition field per byte.
    pub cr: [u8; 8],
    /// XER's carry, and summary overflow and overflow.
    pub ca: u8,
    pub so: u8,
    pub ov: u8,
    pub string_bytes: u8,
    pub pc: u32,
    pub lr: u32,
    pub ctr: u32,
    pub msr: u32,
    pub fpscr: u32,
    /// Cycles left until something else has to happen.
    pub slice: i32,
    pub gqr: [u32; 8],
    pub srr0: u32,
    pub srr1: u32,
    pub dar: u32,
    pub dsisr: u32,
    pub reserved: u32,
    pub sr: [u32; 16],
    /// The gather pipe: writes to the graphics processor on their way.
    pub pipe: [u8; 40],
    pub pipe_bytes: u32,
    pub spr: Box<[u32; 1024]>,
}

impl Default for Cpu {
    fn default() -> Self {
        Self {
            ps: [[0.0; 2]; 32],
            gpr: [0; 32],
            cr: [0; 8],
            ca: 0,
            so: 0,
            ov: 0,
            string_bytes: 0,
            pc: 0,
            lr: 0,
            ctr: 0,
            msr: 0,
            fpscr: 0,
            slice: 0,
            gqr: [0; 8],
            srr0: 0,
            srr1: 0,
            dar: 0,
            dsisr: 0,
            reserved: 0,
            sr: [0; 16],
            pipe: [0; 40],
            pipe_bytes: 0,
            spr: Box::new([0; 1024]),
        }
    }
}

impl Cpu {
    pub fn cr(&self) -> u32 {
        self.cr.iter().fold(0, |cr, &f| cr << 4 | u32::from(f))
    }

    pub fn set_cr(&mut self, value: u32) {
        for (i, field) in self.cr.iter_mut().enumerate() {
            *field = (value >> (28 - 4 * i) & 15) as u8;
        }
    }

    pub fn cr_bit(&self, bit: u32) -> bool {
        self.cr[(bit >> 2 & 7) as usize] >> (3 - (bit & 3)) & 1 != 0
    }

    pub fn set_cr_bit(&mut self, bit: u32, value: bool) {
        let shift = 3 - (bit & 3);
        let field = &mut self.cr[(bit >> 2 & 7) as usize];
        *field = *field & !(1 << shift) | u8::from(value) << shift;
    }

    pub fn xer(&self) -> u32 {
        u32::from(self.so) << 31
            | u32::from(self.ov) << 30
            | u32::from(self.ca) << 29
            | u32::from(self.string_bytes)
    }

    pub fn set_xer(&mut self, value: u32) {
        self.so = (value >> 31) as u8;
        self.ov = (value >> 30 & 1) as u8;
        self.ca = (value >> 29 & 1) as u8;
        self.string_bytes = (value & 0x7F) as u8;
    }

    /// Condition field 0 for a result.
    pub fn record(&mut self, value: u32) {
        self.compare(0, &(value as i32), &0);
    }

    pub fn compare<T: Ord>(&mut self, field: usize, a: &T, b: &T) {
        self.cr[field] = self.so
            | match a.cmp(b) {
                std::cmp::Ordering::Less => LT,
                std::cmp::Ordering::Equal => EQ,
                std::cmp::Ordering::Greater => GT,
            };
    }

    /// Goes to an exception's handler; `back` is where it returns to.
    pub fn interrupt(&mut self, vector: u32, back: u32, reason: u32) {
        self.srr0 = back;
        self.srr1 = self.msr & msr::SAVED | reason;
        self.msr &= msr::KEPT;
        self.pc = vector
            + if self.msr & msr::IP != 0 {
                0xFFF0_0000
            } else {
                0
            };
    }
}
