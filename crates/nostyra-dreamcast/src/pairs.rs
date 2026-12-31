//! Pairs of instructions that often follow each other, in all games. Finding the code for a kind
//! takes about as long as a simple instruction, so the first of them also runs the second one.
//!
//! The first one's place in the decoded code says so. The second one stays as it is, for
//! whoever jumps right to it, and may begin the next pair. Nothing of this can be seen by
//! programs: both do what they do alone, and time and events are looked at as if they were.

use crate::op::{kind, Op};

/// Calls a macro with all pairs: a name, the first kind, `=>`, and what follows. That is
/// `plain`, or the way in which the second one jumps.
macro_rules! with_pairs {
    ($then:ident $($more:tt)*) => {
        $then! {
            plain {
                FmovLoadIncFmovLoadInc FmovLoadInc FmovLoadInc,
                FmovStoreDecFmovStoreDec FmovStoreDec FmovStoreDec,
                FmulFmovStoreDec Fmul FmovStoreDec,
                StoreAtLStoreAtL StoreAtL StoreAtL,
                AddImmFmovLoadInc AddImm FmovLoadInc,
                LoadAtLLoadAtL LoadAtL LoadAtL,
                LoadPcLLoadL LoadPcL LoadL,
                FmovStoreDecFmul FmovStoreDec Fmul,
                MovAddImm Mov AddImm,
                FmovLoadIncAddImm FmovLoadInc AddImm,
                LoadLCmpHi LoadL CmpHi,
                LoadAtLStoreAtL LoadAtL StoreAtL,
                FmovLoadIndexMovImm FmovLoadIndex MovImm,
                LoadIncLLoadIncL LoadIncL LoadIncL,
                FmovStoreIndexMovImm FmovStoreIndex MovImm,
                AddImmPref AddImm Pref,
                AddImmFmovStoreDec AddImm FmovStoreDec,
                Fldi1AddImm Fldi1 AddImm,
                Fldi0Dt Fldi0 Dt,
                FaddFldi1 Fadd Fldi1,
                FmovLoadFmul FmovLoad Fmul,
                FmovLoadIncFtrv FmovLoadInc Ftrv,
                AddImmFldi0 AddImm Fldi0,
                FmovLoadIncMov FmovLoadInc Mov,
                StoreDecLStoreDecL StoreDecL StoreDecL,
                Fldi0AddImm Fldi0 AddImm,
                MovFldi0 Mov Fldi0,
                MovImmFmovLoadIndex MovImm FmovLoadIndex,
                FldsFipr Flds Fipr,
                DtLoadIncL Dt LoadIncL,
                LoadLLoadPcL LoadL LoadPcL,
                StoreAtLLoadAtL StoreAtL LoadAtL,
                Fldi0Fadd Fldi0 Fadd,
                FtrvFldi0 Ftrv Fldi0,
                FmovRegFmul FmovReg Fmul,
                TstFmovStoreDec Tst FmovStoreDec,
                FmovStoreDecTst FmovStoreDec Tst,
                FmulFmul Fmul Fmul,
                LoadLTst LoadL Tst,
                AddLoadAtL Add LoadAtL,
                TstImmLoadIncL TstImm LoadIncL,
                FiprTstImm Fipr TstImm,
                LoadIncWLoadIncW LoadIncW LoadIncW,
                AddAdd Add Add,
                AddImmFcmpGt AddImm FcmpGt,
                PrefAddImm Pref AddImm,
                FmovRegFmovReg FmovReg FmovReg,
                MovImmFmovStoreIndex MovImm FmovStoreIndex,
                FmovStoreDecAddImm FmovStoreDec AddImm,
                AddImmAddImm AddImm AddImm,
                AndShld And Shld,
                ShldAdd Shld Add,
            }
            jumps {
                TstBf Tst Bf,
                TstBt Tst Bt,
                LoadIncLBtS LoadIncL BtS,
                FmovStoreDecBtS FmovStoreDec BtS,
                PrefBfS Pref BfS,
                CmpHiBt CmpHi Bt,
                FmovLoadIncBra FmovLoadInc Bra,
                LoadIncLBfS LoadIncL BfS,
                PrefBra Pref Bra,
                FmovStoreDecBfS FmovStoreDec BfS,
                CmpGtBt CmpGt Bt,
                CmpPzBf CmpPz Bf,
                DtBfS Dt BfS,
            }
            $($more)*
        }
    };
}
#[cfg(target_arch = "wasm32")]
pub(crate) use with_pairs;

macro_rules! numbers {
    (plain { $($name:ident $first:ident $second:ident,)* }
     jumps { $($jump:ident $before:ident $how:ident,)* }) => {
        #[repr(u8)]
        #[allow(clippy::enum_variant_names)]
        #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
        enum Number { Before = kind::LAST, $($name,)* $($jump,)* }
        /// The kinds of pairs. They go on behind those of single instructions.
        #[cfg(target_arch = "wasm32")]
        #[allow(non_upper_case_globals)]
        pub mod pair {
            $(pub const $name: u8 = super::Number::$name as u8;)*
            $(pub const $jump: u8 = super::Number::$jump as u8;)*
        }
        const PAIRS: &[[u8; 2]] = &[
            $([kind::$first, kind::$second],)*
            $([kind::$before, kind::$how],)*
        ];
    };
}
with_pairs!(numbers);

const FIRST: usize = Number::Before as usize + 1;

/// The instruction that stands there, without the one behind it.
pub fn single(op: Op) -> Op {
    match usize::from(op.kind()).checked_sub(FIRST) {
        Some(pair) => op.with_kind(PAIRS[pair][0]),
        None => op,
    }
}

/// The kind of an instruction, and that of a second one that it runs as well.
#[cfg(not(target_arch = "wasm32"))]
pub const fn parts(kind: u8) -> [Option<u8>; 2] {
    match (kind as usize).checked_sub(FIRST) {
        Some(pair) if pair < PAIRS.len() => [Some(PAIRS[pair][0]), Some(PAIRS[pair][1])],
        _ => [Some(kind), None],
    }
}

/// Joins what follows each other in a run.
pub fn join(ops: &mut [u64]) {
    for at in 1..ops.len() {
        let [first, second] = [Op(ops[at - 1]), Op(ops[at])];
        let kinds = [first.kind(), second.kind()];
        if let Some(pair) = PAIRS.iter().position(|pair| *pair == kinds) {
            ops[at - 1] = first.with_kind((FIRST + pair) as u8).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_know_their_first_instruction() {
        assert!(FIRST + PAIRS.len() <= 256);
        for (number, [first, second]) in PAIRS.iter().enumerate() {
            let mut ops = [*first, *second].map(|kind| Op::new(kind, 3, 5, 77).0 | 9 << 48);
            let before = ops;
            join(&mut ops);
            assert_eq!(usize::from(Op(ops[0]).kind()), FIRST + number);
            assert_eq!(single(Op(ops[0])), Op(before[0]));
            assert_eq!(ops[1], before[1]);
        }
    }
}
