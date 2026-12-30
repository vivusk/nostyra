//! For each instruction of the main processor a function of its own, in which everything
//! that its number says is known already.

use super::op::Op;
use crate::console::Console;
use crate::vu::pair::Word;
use crate::vu::upper::{Kind, Upper};

pub type Run = fn(&mut Console, u32);

fn plain<const KIND: u32>(console: &mut Console, code: u32) {
    console.execute_as(KIND, code);
}

fn special<const FUNCTION: u32>(console: &mut Console, code: u32) {
    console.special_as(FUNCTION, Op(code));
}

fn single<const FUNCTION: u32>(console: &mut Console, code: u32) {
    console.single_as(FUNCTION, Op(code));
}

fn vector<const NUMBER: u32>(console: &mut Console, code: u32) {
    console.numbered::<NUMBER>(Word(code & 0x01FF_FFFF));
}

macro_rules! all {
    ($run:ident $($number:literal)*) => { [$($run::<$number>),*] };
}

macro_rules! sixty_four {
    ($run:ident $($more:literal)*) => {
        all!($run 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28
            29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56
            57 58 59 60 61 62 63 $($more)*)
    };
}

static PLAIN: [Run; 64] = sixty_four!(plain);
static SPECIAL: [Run; 64] = sixty_four!(special);
static SINGLE: [Run; 64] = sixty_four!(single);
static VECTOR: [Run; 132] = sixty_four!(vector 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79
    80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107
    108 109 110 111 112 113 114 115 116 117 118 119 120 121 122 123 124 125 126 127 128 129 130
    131);

/// The function for an instruction of the vector unit as a coprocessor.
pub fn of_vector(op: Word) -> Option<Run> {
    VECTOR.get(op.number() as usize).copied()
}

/// The function for an instruction that is no branch.
pub fn of(code: u32) -> Run {
    let op = Op(code);
    match (op.kind(), op.rs()) {
        (0, _) => SPECIAL[op.function() as usize],
        (17, 16) => SINGLE[op.function() as usize],
        (18, 16..) => of_vector(Word(code)).unwrap_or(plain::<18>),
        (kind, _) => PLAIN[kind as usize],
    }
}

/// Whether an instruction does nothing but calculate: neither the time nor where the
/// program is matters to it.
pub fn calculates(code: u32) -> bool {
    let op = Op(code);
    match (op.kind(), op.rs()) {
        (0, _) => matches!(
            op.function(),
            0 | 2..=4 | 6 | 7 | 10 | 11 | 15..=20 | 22..=27 | 32..=52 | 54 | 56 | 58..=60 | 62 | 63
        ),
        (8..=15 | 24 | 25 | 47 | 51, _) => true,
        (17, 0 | 2 | 4 | 6) => true,
        (17, 16) => matches!(
            op.function(),
            0..=7 | 22 | 24..=26 | 28..=31 | 36 | 40 | 41 | 48 | 50 | 52 | 54
        ),
        (18, 1 | 5) => true,
        (18, 16..) => match Word(code).number() {
            48..=53 | 95 | 111..=131 => true,
            number @ (0..=47 | 58..=110) => Upper::of(number).kind != Kind::Nothing,
            _ => false,
        },
        _ => false,
    }
}
