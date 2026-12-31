//! Pairs of instructions that often follow each other. Finding the code for a kind takes about
//! as long as a simple instruction, so the first of them also runs the second one.
//!
//! The first one's place in the decoded code says so. The second one stays as it is, for
//! whoever jumps right to it, and may begin the next pair. Nothing of this can be seen by
//! programs: both do what they do alone.

use crate::op::{kind, Op};

/// Calls a macro with all pairs: a name, the first kind and the second one, which is `plain`,
/// or a jump.
macro_rules! with_pairs {
    ($then:ident $($more:tt)*) => {
        $then! {
            plain {
                LwLw Lw Lw,
                SwSw Sw Sw,
                ConstConst Const Const,
                ConstLw Const Lw,
                LwConst Lw Const,
                LwMove Lw Move,
                MoveMove Move Move,
                AdduLw Addu Lw,
                AddiuSw Addiu Sw,
                AddiuAddiu Addiu Addiu,
                AddiuMove Addiu Move,
                SwConst Sw Const,
                SwMove Sw Move,
                ConstSw Const Sw,
                MoveSw Move Sw,
                SllAddu Sll Addu,
                Lwc1Lwc1 Lwc1 Lwc1,
                Swc1Swc1 Swc1 Swc1,
                LvQLvQ LvQ LvQ,
                SvQSvQ SvQ SvQ,
            }
            jumps {
                MoveJalLate Move JalLate,
                LwBeqz Lw Beqz,
                LwBnez Lw Bnez,
                SltuBnez Sltu Bnez,
                SltBnez Slt Bnez,
                SltBeqz Slt Beqz,
                SltiBnez Slti Bnez,
                AndiBeqz Andi Beqz,
                AndiBnez Andi Bnez,
                AddiuBnezLate Addiu BnezLate,
                AddiuBneLate Addiu BneLate,
                AddiuJrLate Addiu JrLate,
                NopJr Nop Jr,
            }
            $($more)*
        }
    };
}
pub(crate) use with_pairs;

macro_rules! numbers {
    (plain { $($name:ident $first:ident $second:ident,)* }
     jumps { $($jump:ident $before:ident $how:ident,)* }) => {
        #[repr(u16)]
        #[allow(clippy::enum_variant_names)]
        enum Number { Before = kind::LAST, $($name,)* $($jump,)* }
        /// The kinds of pairs. They go on behind those of single instructions.
        #[allow(non_upper_case_globals)]
        pub mod pair {
            $(pub const $name: u16 = super::Number::$name as u16;)*
            $(pub const $jump: u16 = super::Number::$jump as u16;)*
        }
        const PAIRS: &[[u16; 2]] = &[
            $([kind::$first, kind::$second],)*
            $([kind::$before, kind::$how],)*
        ];
    };
}
with_pairs!(numbers);

const FIRST: usize = Number::Before as usize + 1;
/// So many kinds are there, with those of pairs.
#[cfg(not(target_arch = "wasm32"))]
pub const KINDS: usize = FIRST + PAIRS.len();

/// The kind of an instruction, and that of a second one that it runs as well. Otherwise 0.
pub const fn parts(kind: u16) -> [u16; 2] {
    let pair = (kind as usize).wrapping_sub(FIRST);
    if pair < PAIRS.len() {
        PAIRS[pair]
    } else {
        [kind, kind::Undecoded]
    }
}

/// By both kinds, the number of a pair, or 0.
static TABLE: [[u8; 256]; 256] = {
    let mut table = [[0; 256]; 256];
    let mut i = 0;
    while i < PAIRS.len() {
        table[PAIRS[i][0] as usize][PAIRS[i][1] as usize] = i as u8 + 1;
        i += 1;
    }
    table
};

/// Joins what follows each other in a run.
pub fn join(ops: &mut [u64]) {
    for at in 1..ops.len() {
        let [first, second] = [Op(ops[at - 1]), Op(ops[at])];
        let [a, b] = [first.kind(), second.kind()].map(usize::from);
        // The second one may be joined already.
        let pair = TABLE
            .get(a)
            .and_then(|row| row.get(b))
            .copied()
            .unwrap_or(0);
        if pair != 0 {
            ops[at - 1] = first.with_kind((FIRST + usize::from(pair) - 1) as u16).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_know_their_first_instruction() {
        assert!(FIRST + PAIRS.len() <= 512 && PAIRS.len() < 256 && FIRST <= 256);
        for (number, [first, second]) in PAIRS.iter().enumerate() {
            let mut ops = [*first, *second].map(|kind| Op::new(kind, 3, 5, 7, -77).0 | 9 << 48);
            let before = ops;
            join(&mut ops);
            assert_eq!(usize::from(Op(ops[0]).kind()), FIRST + number);
            assert_eq!(Op(ops[0]).with_kind(*first), Op(before[0]));
            assert_eq!(ops[1], before[1]);
        }
    }
}
