//! Which function executes which opcode.

use std::marker::PhantomData;

use super::address::*;
use super::arithmetic::*;
use super::bits::{CHANGE, CLEAR, TEST};
use super::shifts::*;
use super::size::{Byte, Long, Size, Word};
use super::{Handler, M68k, M68kBus};

pub(super) struct Table<BUS>(PhantomData<BUS>);

impl<BUS: M68kBus> Table<BUS> {
    pub(super) const HANDLERS: &'static [Handler<BUS>; 0x1_0000] = &build();
}

const fn build<BUS: M68kBus>() -> [Handler<BUS>; 0x1_0000] {
    let mut table = [M68k::op_illegal::<BUS> as Handler<BUS>; 0x1_0000];
    let mut opcode = 0;
    while opcode < 0x1_0000 {
        if let Some(handler) = decode::<BUS>(opcode as u16) {
            table[opcode] = handler;
        }
        opcode += 1;
    }
    table
}

/// Picks the instance of a function for an addressing mode. Modes that are not listed are
/// illegal for the instruction.
macro_rules! by_mode {
    ($mode:expr, [$($m:ident),*], $name:ident, $($before:tt),* ; $($after:tt),*) => {
        by_mode!($mode, [$($m),*], $name, [$($before,)*] [$(, $after)*])
    };
    ($mode:expr, [$($m:ident),*], $name:ident, $before:tt $after:tt) => {
        match $mode {
            $($m => Some(instance!($name, $before $m $after)),)*
            _ => None,
        }
    };
}
macro_rules! instance {
    ($name:ident, [$($before:tt)*] $m:ident [$($after:tt)*]) => {
        M68k::$name::<$($before)* $m $($after)*> as Handler<BUS>
    };
}

/// Modes by what can be done with them.
macro_rules! any {
    ($mode:expr, $($rest:tt)*) => {
        by_mode!($mode, [DATA, ADDRESS, INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED,
            SHORT, ABSOLUTE, PC_DISPLACED, PC_INDEXED, IMMEDIATE], $($rest)*)
    };
}
macro_rules! data {
    ($mode:expr, $($rest:tt)*) => {
        by_mode!($mode, [DATA, INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED, SHORT,
            ABSOLUTE, PC_DISPLACED, PC_INDEXED, IMMEDIATE], $($rest)*)
    };
}
macro_rules! changeable {
    ($mode:expr, $($rest:tt)*) => {
        by_mode!($mode, [DATA, INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED, SHORT,
            ABSOLUTE], $($rest)*)
    };
}
macro_rules! memory {
    ($mode:expr, $($rest:tt)*) => {
        by_mode!($mode, [INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED, SHORT,
            ABSOLUTE], $($rest)*)
    };
}
macro_rules! control {
    ($mode:expr, $($rest:tt)*) => {
        by_mode!($mode, [INDIRECT, DISPLACED, INDEXED, SHORT, ABSOLUTE, PC_DISPLACED, PC_INDEXED],
            $($rest)*)
    };
}

/// The same for the size in bits 6 and 7.
macro_rules! by_size {
    ($size:expr, $S:ident => $handler:expr) => {
        match $size & 3 {
            0 => {
                type $S = Byte;
                $handler
            }
            1 => {
                type $S = Word;
                $handler
            }
            2 => {
                type $S = Long;
                $handler
            }
            _ => None,
        }
    };
}

const fn decode<BUS: M68kBus>(opcode: u16) -> Option<Handler<BUS>> {
    let Some(mode) = mode_of(opcode) else {
        return decode_other(opcode);
    };
    let handler = match opcode >> 12 {
        0 => immediate_and_bits(opcode, mode),
        1 => by_target::<BUS, Byte>(opcode, mode),
        2 => by_target::<BUS, Long>(opcode, mode),
        3 => by_target::<BUS, Word>(opcode, mode),
        4 => miscellaneous(opcode, mode),
        5 => match (opcode >> 6 & 3, opcode & 0x100 == 0) {
            (3, _) => changeable!(mode, op_scc, BUS;),
            (0, _) if mode == ADDRESS => None,
            (size, true) => by_size!(size, S => quick::<BUS, S, ADD>(mode)),
            (size, false) => by_size!(size, S => quick::<BUS, S, SUB>(mode)),
        },
        8 => match opcode >> 6 & 7 {
            3 => data!(mode, op_divide, BUS, false;),
            7 => data!(mode, op_divide, BUS, true;),
            size @ 0..=2 => by_size!(size, S => data!(mode, op_to_register, BUS, S, OR;)),
            size => by_size!(size, S => memory!(mode, op_from_register, BUS, S, OR;)),
        },
        9 => add_or_subtract::<BUS, SUB>(opcode, mode),
        0xB => match opcode >> 6 & 7 {
            3 => any!(mode, op_address, BUS, Word, CMP;),
            7 => any!(mode, op_address, BUS, Long, CMP;),
            0 if mode == ADDRESS => None,
            size @ 0..=2 => by_size!(size, S => any!(mode, op_to_register, BUS, S, CMP;)),
            size => by_size!(size, S => changeable!(mode, op_from_register, BUS, S, EOR;)),
        },
        0xC => match opcode >> 6 & 7 {
            3 => data!(mode, op_multiply, BUS, false;),
            7 => data!(mode, op_multiply, BUS, true;),
            size @ 0..=2 => by_size!(size, S => data!(mode, op_to_register, BUS, S, AND;)),
            size => by_size!(size, S => memory!(mode, op_from_register, BUS, S, AND;)),
        },
        0xD => add_or_subtract::<BUS, ADD>(opcode, mode),
        0xE if opcode & 0xC0 == 0xC0 => match opcode >> 8 & 0xF {
            0 => memory!(mode, op_shift_memory, BUS, ARITHMETIC, false;),
            1 => memory!(mode, op_shift_memory, BUS, ARITHMETIC, true;),
            2 => memory!(mode, op_shift_memory, BUS, LOGICAL, false;),
            3 => memory!(mode, op_shift_memory, BUS, LOGICAL, true;),
            4 => memory!(mode, op_shift_memory, BUS, ROTATE_EXTENDED, false;),
            5 => memory!(mode, op_shift_memory, BUS, ROTATE_EXTENDED, true;),
            6 => memory!(mode, op_shift_memory, BUS, ROTATE, false;),
            7 => memory!(mode, op_shift_memory, BUS, ROTATE, true;),
            _ => None,
        },
        _ => None,
    };
    match handler {
        None => decode_other(opcode),
        handler => handler,
    }
}

const fn by_target<BUS: M68kBus, S: Size>(opcode: u16, mode: u8) -> Option<Handler<BUS>> {
    if S::BYTES == 1 && mode == ADDRESS {
        return None;
    }
    // The target's register and mode are the other way round.
    match mode_of(opcode >> 9 & 7 | opcode >> 3 & 0x38) {
        Some(DATA) => any!(mode, op_move, BUS, S; DATA),
        Some(ADDRESS) if S::BYTES == 1 => None,
        Some(ADDRESS) => any!(mode, op_movea, BUS, S;),
        Some(INDIRECT) => any!(mode, op_move, BUS, S; INDIRECT),
        Some(POSTINCREMENT) => any!(mode, op_move, BUS, S; POSTINCREMENT),
        Some(PREDECREMENT) => any!(mode, op_move, BUS, S; PREDECREMENT),
        Some(DISPLACED) => any!(mode, op_move, BUS, S; DISPLACED),
        Some(INDEXED) => any!(mode, op_move, BUS, S; INDEXED),
        Some(SHORT) => any!(mode, op_move, BUS, S; SHORT),
        Some(ABSOLUTE) => any!(mode, op_move, BUS, S; ABSOLUTE),
        _ => None,
    }
}

const fn quick<BUS: M68kBus, S: Size, const OP: u8>(mode: u8) -> Option<Handler<BUS>> {
    by_mode!(mode, [DATA, ADDRESS, INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED,
        SHORT, ABSOLUTE], op_quick, BUS, S, OP;)
}

const fn add_or_subtract<BUS: M68kBus, const OP: u8>(
    opcode: u16,
    mode: u8,
) -> Option<Handler<BUS>> {
    match opcode >> 6 & 7 {
        3 => any!(mode, op_address, BUS, Word, OP;),
        7 => any!(mode, op_address, BUS, Long, OP;),
        0 if mode == ADDRESS => None,
        size @ 0..=2 => by_size!(size, S => any!(mode, op_to_register, BUS, S, OP;)),
        size => by_size!(size, S => memory!(mode, op_from_register, BUS, S, OP;)),
    }
}

const fn immediate_and_bits<BUS: M68kBus>(opcode: u16, mode: u8) -> Option<Handler<BUS>> {
    if opcode & 0x100 != 0 {
        return match opcode >> 6 & 3 {
            0 => data!(mode, op_bit, BUS, TEST; false),
            1 => changeable!(mode, op_bit, BUS, CHANGE; false),
            2 => changeable!(mode, op_bit, BUS, CLEAR; false),
            _ => changeable!(mode, op_bit, BUS, 3; false),
        };
    }
    let size = opcode >> 6 & 3;
    match opcode >> 9 & 7 {
        0 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, OR;)),
        1 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, AND;)),
        2 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, SUB;)),
        3 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, ADD;)),
        4 => match size {
            0 => by_mode!(mode, [DATA, INDIRECT, POSTINCREMENT, PREDECREMENT, DISPLACED, INDEXED,
                SHORT, ABSOLUTE, PC_DISPLACED, PC_INDEXED], op_bit, BUS, TEST; true),
            1 => changeable!(mode, op_bit, BUS, CHANGE; true),
            2 => changeable!(mode, op_bit, BUS, CLEAR; true),
            _ => changeable!(mode, op_bit, BUS, 3; true),
        },
        5 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, EOR;)),
        6 => by_size!(size, S => changeable!(mode, op_immediate, BUS, S, CMP;)),
        _ => None,
    }
}

const fn miscellaneous<BUS: M68kBus>(opcode: u16, mode: u8) -> Option<Handler<BUS>> {
    let size = opcode >> 6 & 3;
    match opcode >> 6 & 0x3F {
        0x03 => changeable!(mode, op_move_from_sr, BUS;),
        0x13 => data!(mode, op_move_to_ccr, BUS;),
        0x1B => data!(mode, op_move_to_sr, BUS;),
        0x00..=0x02 => by_size!(size, S => changeable!(mode, op_single, BUS, S, NEGX;)),
        0x08..=0x0A => by_size!(size, S => changeable!(mode, op_single, BUS, S, CLR;)),
        0x10..=0x12 => by_size!(size, S => changeable!(mode, op_single, BUS, S, NEG;)),
        0x18..=0x1A => by_size!(size, S => changeable!(mode, op_single, BUS, S, NOT;)),
        0x20 => changeable!(mode, op_nbcd, BUS;),
        0x21 => control!(mode, op_pea, BUS;),
        0x22 => by_mode!(mode, [INDIRECT, PREDECREMENT, DISPLACED, INDEXED, SHORT, ABSOLUTE],
            op_movem_store, BUS, Word;),
        0x23 => by_mode!(mode, [INDIRECT, PREDECREMENT, DISPLACED, INDEXED, SHORT, ABSOLUTE],
            op_movem_store, BUS, Long;),
        0x32 => by_mode!(mode, [INDIRECT, POSTINCREMENT, DISPLACED, INDEXED, SHORT, ABSOLUTE,
            PC_DISPLACED, PC_INDEXED], op_movem_load, BUS, Word;),
        0x33 => by_mode!(mode, [INDIRECT, POSTINCREMENT, DISPLACED, INDEXED, SHORT, ABSOLUTE,
            PC_DISPLACED, PC_INDEXED], op_movem_load, BUS, Long;),
        0x28..=0x2A => by_size!(size, S => changeable!(mode, op_tst, BUS, S;)),
        0x2B if opcode != 0x4AFC => changeable!(mode, op_tas, BUS;),
        0x3A => control!(mode, op_jsr, BUS;),
        0x3B => control!(mode, op_jmp, BUS;),
        bits if bits & 7 == 6 => data!(mode, op_chk, BUS;),
        bits if bits & 7 == 7 => control!(mode, op_lea, BUS;),
        _ => None,
    }
}

/// Everything without a general operand.
const fn decode_other<BUS: M68kBus>(opcode: u16) -> Option<Handler<BUS>> {
    let size = opcode >> 6 & 3;
    let memory = opcode & 8 != 0;
    Some(match opcode {
        0x003C => M68k::op_immediate_sr::<BUS, OR, false>,
        0x007C => M68k::op_immediate_sr::<BUS, OR, true>,
        0x023C => M68k::op_immediate_sr::<BUS, AND, false>,
        0x027C => M68k::op_immediate_sr::<BUS, AND, true>,
        0x0A3C => M68k::op_immediate_sr::<BUS, EOR, false>,
        0x0A7C => M68k::op_immediate_sr::<BUS, EOR, true>,
        0x4E70 => M68k::op_reset::<BUS>,
        0x4E71 => M68k::op_nop::<BUS>,
        0x4E72 => M68k::op_stop::<BUS>,
        0x4E73 => M68k::op_rte::<BUS>,
        0x4E75 => M68k::op_rts::<BUS>,
        0x4E76 => M68k::op_trapv::<BUS>,
        0x4E77 => M68k::op_rtr::<BUS>,
        _ => match (opcode >> 12, opcode >> 3 & 0x1FF) {
            (0, bits) if bits & 0x27 == 0x21 => match opcode >> 6 & 3 {
                0 => M68k::op_movep::<BUS, Word, false>,
                1 => M68k::op_movep::<BUS, Long, false>,
                2 => M68k::op_movep::<BUS, Word, true>,
                _ => M68k::op_movep::<BUS, Long, true>,
            },
            (4, 0x108) => M68k::op_swap::<BUS>,
            (4, 0x110) => M68k::op_ext_word::<BUS>,
            (4, 0x118) => M68k::op_ext_long::<BUS>,
            (4, 0x1C8 | 0x1C9) => M68k::op_trap::<BUS>,
            (4, 0x1CA) => M68k::op_link::<BUS>,
            (4, 0x1CB) => M68k::op_unlk::<BUS>,
            (4, 0x1CC) => M68k::op_move_usp::<BUS, false>,
            (4, 0x1CD) => M68k::op_move_usp::<BUS, true>,
            (5, bits) if bits & 0x1F == 0x19 => return dbcc(opcode >> 8 & 0xF),
            (6, _) => return branch(opcode),
            (7, _) if opcode & 0x100 == 0 => M68k::op_moveq::<BUS>,
            (8, bits) if bits & 0x3E == 0x20 => {
                if memory {
                    M68k::op_decimal::<BUS, SUB, true>
                } else {
                    M68k::op_decimal::<BUS, SUB, false>
                }
            }
            (0xC, bits) if bits & 0x3E == 0x20 => {
                if memory {
                    M68k::op_decimal::<BUS, ADD, true>
                } else {
                    M68k::op_decimal::<BUS, ADD, false>
                }
            }
            (0xC, bits) if matches!(bits & 0x3F, 0x28 | 0x29 | 0x31) => M68k::op_exg::<BUS>,
            (9, bits) if bits & 0x26 == 0x20 => return extended::<BUS, SUB>(size, memory),
            (0xD, bits) if bits & 0x26 == 0x20 => return extended::<BUS, ADD>(size, memory),
            (0xB, bits) if bits & 0x27 == 0x21 => {
                return by_size!(size, S => Some(M68k::op_cmpm::<BUS, S>));
            }
            (0xE, _) => return shift(opcode),
            _ => return None,
        },
    })
}

const fn extended<BUS: M68kBus, const OP: u8>(size: u16, memory: bool) -> Option<Handler<BUS>> {
    if memory {
        by_size!(size, S => Some(M68k::op_extended::<BUS, S, OP, true> as Handler<BUS>))
    } else {
        by_size!(size, S => Some(M68k::op_extended::<BUS, S, OP, false> as Handler<BUS>))
    }
}

macro_rules! by_condition {
    ($number:expr, $name:ident $(, $after:tt)*) => {
        match $number {
            0 => M68k::$name::<BUS, 0 $(, $after)*>,
            1 => M68k::$name::<BUS, 1 $(, $after)*>,
            2 => M68k::$name::<BUS, 2 $(, $after)*>,
            3 => M68k::$name::<BUS, 3 $(, $after)*>,
            4 => M68k::$name::<BUS, 4 $(, $after)*>,
            5 => M68k::$name::<BUS, 5 $(, $after)*>,
            6 => M68k::$name::<BUS, 6 $(, $after)*>,
            7 => M68k::$name::<BUS, 7 $(, $after)*>,
            8 => M68k::$name::<BUS, 8 $(, $after)*>,
            9 => M68k::$name::<BUS, 9 $(, $after)*>,
            10 => M68k::$name::<BUS, 10 $(, $after)*>,
            11 => M68k::$name::<BUS, 11 $(, $after)*>,
            12 => M68k::$name::<BUS, 12 $(, $after)*>,
            13 => M68k::$name::<BUS, 13 $(, $after)*>,
            14 => M68k::$name::<BUS, 14 $(, $after)*>,
            _ => M68k::$name::<BUS, 15 $(, $after)*>,
        }
    };
}

const fn dbcc<BUS: M68kBus>(condition: u16) -> Option<Handler<BUS>> {
    Some(by_condition!(condition, op_dbcc))
}

const fn branch<BUS: M68kBus>(opcode: u16) -> Option<Handler<BUS>> {
    let word = opcode & 0xFF == 0;
    Some(match (opcode >> 8 & 0xF, word) {
        (1, true) => M68k::op_bsr::<BUS, true>,
        (1, false) => M68k::op_bsr::<BUS, false>,
        (condition, true) => by_condition!(condition, op_bcc, true),
        (condition, false) => by_condition!(condition, op_bcc, false),
    })
}

const fn shift<BUS: M68kBus>(opcode: u16) -> Option<Handler<BUS>> {
    macro_rules! pick {
        ($($number:literal: $kind:ident, $left:literal, $by:literal;)*) => {
            match (opcode >> 3 & 3) << 2 | (opcode >> 8 & 1) << 1 | opcode >> 5 & 1 {
                $($number => by_size!(opcode >> 6, S =>
                    Some(M68k::op_shift::<BUS, S, $kind, $left, $by> as Handler<BUS>)),)*
                _ => None,
            }
        };
    }
    pick! {
        0: ARITHMETIC, false, false; 1: ARITHMETIC, false, true;
        2: ARITHMETIC, true, false; 3: ARITHMETIC, true, true;
        4: LOGICAL, false, false; 5: LOGICAL, false, true;
        6: LOGICAL, true, false; 7: LOGICAL, true, true;
        8: ROTATE_EXTENDED, false, false; 9: ROTATE_EXTENDED, false, true;
        10: ROTATE_EXTENDED, true, false; 11: ROTATE_EXTENDED, true, true;
        12: ROTATE, false, false; 13: ROTATE, false, true;
        14: ROTATE, true, false; 15: ROTATE, true, true;
    }
}
