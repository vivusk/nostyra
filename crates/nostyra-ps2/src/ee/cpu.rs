//! The registers of the main processor, the Emotion Engine.

use crate::state::codec::{Codec, Kept};

/// A register of 128 bits, lower half first.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(C, align(16))]
pub struct Quad(pub [u64; 2]);

impl Kept for Quad {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        self.0.sync(codec);
    }
}

impl Quad {
    #[inline(always)]
    pub fn words(self) -> [u32; 4] {
        let [low, high] = self.0;
        [
            low as u32,
            (low >> 32) as u32,
            high as u32,
            (high >> 32) as u32,
        ]
    }

    #[inline(always)]
    pub fn from_words(w: [u32; 4]) -> Self {
        let pair = |low: u32, high: u32| u64::from(low) | u64::from(high) << 32;
        Self([pair(w[0], w[1]), pair(w[2], w[3])])
    }

    #[inline(always)]
    pub fn halves(self) -> [u16; 8] {
        std::array::from_fn(|i| (self.0[i / 4] >> (i % 4 * 16)) as u16)
    }

    #[inline(always)]
    pub fn from_halves(h: [u16; 8]) -> Self {
        let four = |at: usize| (0..4).fold(0, |all, i| all | u64::from(h[at + i]) << (i * 16));
        Self([four(0), four(4)])
    }

    #[inline(always)]
    pub fn bytes(self) -> [u8; 16] {
        std::array::from_fn(|i| (self.0[i / 8] >> (i % 8 * 8)) as u8)
    }

    #[inline(always)]
    pub fn from_bytes(b: [u8; 16]) -> Self {
        let eight = |at: usize| (0..8).fold(0, |all, i| all | u64::from(b[at + i]) << (i * 8));
        Self([eight(0), eight(8)])
    }
}

/// Bits of the status register.
pub mod status {
    /// Interrupts on, for the running program.
    pub const IE: u32 = 1;
    pub const EXL: u32 = 1 << 1;
    pub const ERL: u32 = 1 << 2;
    /// Interrupts on, by `ei` and `di`.
    pub const EIE: u32 = 1 << 16;
}

/// Bits of the floating-point unit's status register.
pub mod fcr31 {
    pub const CONDITION: u32 = 1 << 23;
    pub const INVALID: u32 = 1 << 17;
    pub const DIVIDED_BY_ZERO: u32 = 1 << 16;
    pub const STICKY_INVALID: u32 = 1 << 6;
    pub const STICKY_DIVIDED: u32 = 1 << 5;
}

#[derive(Clone, PartialEq, Debug)]
#[repr(C)]
pub struct Cpu {
    pub gpr: [Quad; 32],
    /// Both multiply units: the lower halves are the first one's.
    pub hi: Quad,
    pub lo: Quad,
    pub fpr: [u32; 32],
    pub acc: u32,
    pub fcr31: u32,
    /// The shift amount of `qfsrv`, in bytes.
    pub sa: u32,
    pub pc: u32,
    /// Cycles left until something happens.
    pub slice: i32,
    /// Where a branch in progress goes, while its delay slot runs.
    pub goal: u32,
    pub cop0: [u32; 32],
}

kept!(Cpu {
    gpr,
    hi,
    lo,
    fpr,
    acc,
    fcr31,
    sa,
    pc,
    slice,
    goal,
    cop0
});

impl Default for Cpu {
    fn default() -> Self {
        let mut cop0 = [0; 32];
        // The coprocessors are usable, interrupts are on.
        cop0[12] = 0x7000_0000 | status::EIE | status::IE;
        // The processor's revision, as the programs of discs look at it.
        cop0[15] = 0x2E20;
        Self {
            gpr: [Quad::default(); 32],
            hi: Quad::default(),
            lo: Quad::default(),
            fpr: [0; 32],
            acc: 0,
            fcr31: 0x0100_0001,
            sa: 0,
            pc: 0,
            slice: 0,
            goal: 0,
            cop0,
        }
    }
}

impl Cpu {
    #[inline(always)]
    pub fn r(&self, number: usize) -> u64 {
        self.gpr[number].0[0]
    }

    #[inline(always)]
    pub fn r32(&self, number: usize) -> u32 {
        self.gpr[number].0[0] as u32
    }

    /// Writes the lower half; the upper one stays.
    #[inline(always)]
    pub fn set(&mut self, number: usize, value: u64) {
        if number != 0 {
            self.gpr[number].0[0] = value;
        }
    }

    /// Writes a result of 32 bits, extended by its sign.
    #[inline(always)]
    pub fn set32(&mut self, number: usize, value: u32) {
        self.set(number, value as i32 as i64 as u64);
    }

    #[inline(always)]
    pub fn set_quad(&mut self, number: usize, value: Quad) {
        if number != 0 {
            self.gpr[number] = value;
        }
    }

    pub fn interrupts_on(&self) -> bool {
        use status::{EIE, ERL, EXL, IE};
        self.cop0[12] & (EIE | ERL | EXL | IE) == EIE | IE
    }
}
