//! The fields of an instruction word of the main processor, and where a block ends.

#[derive(Clone, Copy)]
pub struct Op(pub u32);

impl Op {
    pub const fn kind(self) -> u32 {
        self.0 >> 26
    }
    pub const fn rs(self) -> usize {
        (self.0 >> 21 & 31) as usize
    }
    pub const fn rt(self) -> usize {
        (self.0 >> 16 & 31) as usize
    }
    pub const fn rd(self) -> usize {
        (self.0 >> 11 & 31) as usize
    }
    /// The shift amount, also the second group of multimedia instructions.
    pub const fn sa(self) -> u32 {
        self.0 >> 6 & 31
    }
    pub const fn function(self) -> u32 {
        self.0 & 63
    }
    /// The lower half, extended by its sign.
    pub const fn simm(self) -> u32 {
        self.0 as i16 as i32 as u32
    }
    pub const fn uimm(self) -> u32 {
        self.0 & 0xFFFF
    }
    /// Where a branch at `pc` goes.
    pub const fn near(self, pc: u32) -> u32 {
        pc.wrapping_add(4).wrapping_add(self.simm() << 2)
    }
    /// Where a jump at `pc` goes.
    pub const fn far(self, pc: u32) -> u32 {
        pc.wrapping_add(4) & 0xF000_0000 | (self.0 & 0x03FF_FFFF) << 2
    }
}

/// The most instructions in a block.
pub const LONGEST: u32 = 96;

/// Whether an instruction has a delay slot.
pub const fn branches(code: u32) -> bool {
    let op = Op(code);
    match op.kind() {
        0 => matches!(op.function(), 8 | 9),
        1 => op.rt() & 0xC == 0,
        2..=7 | 20..=23 => true,
        // bc0, bc1, bc2
        16..=18 => op.rs() == 8,
        _ => false,
    }
}

/// Whether nothing after this instruction (and its delay slot) belongs to its block.
pub const fn ends_block(code: u32) -> bool {
    let op = Op(code);
    if branches(code) {
        return true;
    }
    match op.kind() {
        // syscall, break
        0 => matches!(op.function(), 12 | 13),
        // eret, ei
        16 => op.rs() == 16 && matches!(op.function(), 24 | 56),
        _ => false,
    }
}

/// Whether a branch begins a block of its own that is always interpreted: it looks at
/// another unit, or its delay slot (`slot`) holds something that cannot be there.
pub const fn stands_alone(code: u32, slot: u32) -> bool {
    let op = Op(code);
    branches(code) && (matches!(op.kind(), 16 | 18) || ends_block(slot))
}

/// The cycles an instruction costs. The processor starts up to two instructions a cycle,
/// but waits for memory and results; on the whole that is about one a cycle for simple
/// instructions.
pub const fn cycles(code: u32) -> u32 {
    let op = Op(code);
    match op.kind() {
        0 => match op.function() {
            24 | 25 => 2,
            26 | 27 => 18,
            _ => 1,
        },
        17 if op.rs() == 16 => match op.function() {
            3 | 4 | 22 => 7,
            _ => 1,
        },
        18 if op.rs() >= 16 && op.function() >= 60 => match op.0 & 3 | op.0 >> 4 & 0x7C {
            // vdiv, vsqrt, vrsqrt
            56 | 57 => 6,
            58 => 12,
            _ => 1,
        },
        28 => match op.function() {
            24 | 25 => 2,
            26 | 27 => 18,
            _ => 1,
        },
        _ => 1,
    }
}
