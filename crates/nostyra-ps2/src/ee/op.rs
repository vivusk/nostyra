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
#[inline(always)]
pub const fn stands_alone(code: u32, slot: u32) -> bool {
    let op = Op(code);
    branches(code) && (matches!(op.kind(), 16 | 18) || !Op(slot).is_plain() && ends_block(slot))
}

/// The cycles an instruction costs. The processor starts up to two instructions a cycle,
/// but waits for memory and results; on the whole that is about one a cycle for simple
/// instructions.
#[inline(always)]
pub const fn cycles(code: u32) -> u32 {
    let op = Op(code);
    if op.is_plain() {
        return 1;
    }
    cost(code)
}

#[inline(always)]
const fn cost(code: u32) -> u32 {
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

/// For each instruction, by `Op::index`: it costs one cycle and never ends a block, so
/// nothing about it needs a closer look.
const PLAIN: [bool; 128] = {
    let mut plain = [false; 128];
    let mut index = 0;
    while index < 128 {
        plain[index] = match index {
            // Branches, coprocessors, the second group of multiplications.
            0..=7 | 16..=23 | 28 => false,
            // jr, jalr, syscall, break, multiplications and divisions.
            72 | 73 | 76 | 77 | 88..=91 => false,
            _ => true,
        };
        index += 1;
    }
    plain
};

impl Op {
    /// The instruction's kind, and for the kind 0 its function behind the others.
    #[inline(always)]
    pub const fn index(self) -> usize {
        match self.kind() {
            0 => 64 + self.function() as usize,
            kind => kind as usize,
        }
    }

    #[inline(always)]
    pub const fn is_plain(self) -> bool {
        PLAIN[self.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_instructions_and_branches_cost_one_cycle_and_plain_ones_end_no_block() {
        for index in 0..128u32 {
            for rest in [0, 0x0210_0000, 0x0100_0000, 0x001F_FFC0, 0x03FF_FFC0] {
                let code = if index < 64 {
                    index << 26 | rest
                } else {
                    (index - 64) | rest
                };
                if Op(code).is_plain() {
                    assert!(!ends_block(code), "{code:08X}");
                }
                if Op(code).is_plain() || branches(code) {
                    assert_eq!(cost(code), 1, "{code:08X}");
                }
            }
        }
    }
}
