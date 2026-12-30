//! What the actions of plans do. Everything about an instruction that is known when the
//! plan is made is part of the function; the rest stands in the action.

use super::{Action, Flight, Run, NOWHERE};
use crate::float::four;
use crate::vu::elementary::elementary;
use crate::vu::lower::{divided, FCSET, FSSET};
use crate::vu::pair::Word;
use crate::vu::upper::{flags_of, put, status_of, Kind, Second, Upper};
use crate::vu::{status, Vector, Vu};

// ---- upper instructions ----

const ADD: u8 = 0;
const SUBTRACT: u8 = 1;
const MULTIPLY: u8 = 2;
const ADD_PRODUCT: u8 = 3;
const SUBTRACT_PRODUCT: u8 = 4;
const LARGER: u8 = 5;
const SMALLER: u8 = 6;

const WHOLE: u8 = 0;
const FIELD: u8 = 1;
const QUOTIENT: u8 = 2;
const NUMBER: u8 = 3;

/// Where a result goes: all fields of a register or some, the accumulator the same.
const TO_ALL: u8 = 0;
const TO_SOME: u8 = 1;
const TO_ACC: u8 = 2;
const TO_SOME_OF_ACC: u8 = 3;

const SIGN: u32 = 0x8000_0000;

#[inline(always)]
fn give<const TO: u8>(vu: &mut Vu, action: &Action, value: &Vector) {
    let d = action.d as usize & 31;
    match TO {
        TO_ALL => vu.reg.vf[d] = *value,
        TO_SOME => put(&mut vu.reg.vf[d], action.more.into(), value),
        TO_ACC => vu.reg.acc = *value,
        _ => put(&mut vu.reg.acc, action.more.into(), value),
    }
}

/// The calculations that programs mostly consist of.
fn calculate<const KIND: u8, const SECOND: u8, const TO: u8, const CLEAN: bool>(
    vu: &mut Vu,
    _: &mut Flight,
    action: &Action,
) {
    let reg = &vu.reg;
    let s = &reg.vf[action.s as usize & 31];
    let t = &reg.vf[action.t as usize & 31];
    let t = &match SECOND {
        WHOLE => *t,
        FIELD => [t[action.word as usize & 3]; 4],
        QUOTIENT => [reg.q; 4],
        _ => [reg.i; 4],
    };
    let value = match KIND {
        ADD => four::add_known::<CLEAN, CLEAN>(s, t),
        SUBTRACT => four::subtract_known::<CLEAN, CLEAN>(s, t),
        MULTIPLY => four::multiply_known::<CLEAN>(s, t),
        ADD_PRODUCT => {
            let product = four::multiply_known::<CLEAN>(s, t);
            four::add_known::<CLEAN, true>(&reg.acc, &product)
        }
        SUBTRACT_PRODUCT => {
            let product = four::multiply_known::<CLEAN>(s, t);
            four::subtract_known::<CLEAN, true>(&reg.acc, &product)
        }
        LARGER => four::larger(s, t),
        _ => four::smaller(s, t),
    };
    give::<TO>(vu, action, &value);
}

/// The two halves of an outer product.
fn outer<const NUMBER: u32>(vu: &mut Vu, _: &mut Flight, action: &Action) {
    let upper = Upper {
        s: action.s,
        t: action.t,
        ..const { Upper::of(NUMBER) }
    };
    let value = vu.reg.calculate(&upper).unwrap_or_default();
    if upper.accumulator {
        put(&mut vu.reg.acc, action.more.into(), &value);
    } else {
        put(
            &mut vu.reg.vf[action.d as usize & 31],
            action.more.into(),
            &value,
        );
    }
}

fn integers<const TO_INTEGER: bool>(vu: &mut Vu, _: &mut Flight, action: &Action) {
    let s = &vu.reg.vf[action.s as usize & 31];
    let value = if TO_INTEGER {
        four::to_integers(s, action.word)
    } else {
        four::from_integers(s, action.word)
    };
    put(
        &mut vu.reg.vf[action.d as usize & 31],
        action.more.into(),
        &value,
    );
}

fn size(vu: &mut Vu, _: &mut Flight, action: &Action) {
    let s = &vu.reg.vf[action.s as usize & 31];
    let value = four::each(|i| s[i] & !SIGN);
    put(
        &mut vu.reg.vf[action.d as usize & 31],
        action.more.into(),
        &value,
    );
}

/// The action for an upper instruction that has a result. `clean`: every operand is
/// surely a number in range.
pub fn upper(upper: &Upper, op: Word, d: u8, clean: bool) -> Action {
    macro_rules! clean {
        ($($known:tt)*) => {
            if clean { calculate::<$($known)*, true> as Run } else { calculate::<$($known)*, false> }
        };
    }
    macro_rules! to {
        ($($known:tt)*) => {
            match (upper.accumulator, op.fields()) {
                (false, 15) => clean!($($known)*, TO_ALL),
                (false, _) => clean!($($known)*, TO_SOME),
                (true, 15) => clean!($($known)*, TO_ACC),
                (true, _) => clean!($($known)*, TO_SOME_OF_ACC),
            }
        };
    }
    macro_rules! second {
        ($kind:tt) => {
            match upper.second {
                Second::Whole => to!($kind, WHOLE),
                Second::Field(_) => to!($kind, FIELD),
                Second::Quotient => to!($kind, QUOTIENT),
                Second::Number => to!($kind, NUMBER),
            }
        };
    }
    let converts = matches!(upper.kind, Kind::FromInteger | Kind::ToInteger);
    Action {
        run: match upper.kind {
            Kind::Add => second!(ADD),
            Kind::Subtract => second!(SUBTRACT),
            Kind::Multiply => second!(MULTIPLY),
            Kind::AddProduct => second!(ADD_PRODUCT),
            Kind::SubtractProduct => second!(SUBTRACT_PRODUCT),
            Kind::Larger => second!(LARGER),
            Kind::Smaller => second!(SMALLER),
            Kind::FromInteger => integers::<false> as Run,
            Kind::ToInteger => integers::<true> as Run,
            Kind::Size => size as Run,
            Kind::Outer => outer::<110> as Run,
            Kind::SubtractOuter => outer::<46> as Run,
            Kind::Nothing | Kind::Clip => unreachable!("they have no result"),
        },
        word: if converts { upper.shift.into() } else { op.0 },
        d,
        s: upper.s,
        t: upper.t,
        more: op.fields() as u8,
    }
}

/// Keeps the flags of the result that the action before gave, for `s` behind the block's
/// first.
fn mac<const ACC: bool>(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let value = if ACC {
        &vu.reg.acc
    } else {
        &vu.reg.vf[action.d as usize & 31]
    };
    flight.macs[action.s as usize] = flags_of(value, action.more.into());
}

/// The same for a result that went nowhere: it is calculated again.
fn mac_of_nothing(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let value = vu.reg.calculate(&Upper::new(Word(action.word)));
    flight.macs[action.s as usize] = flags_of(&value.unwrap_or_default(), action.more.into());
}

pub fn mac_action(upper: &Upper, op: Word, d: u8, place: usize) -> Action {
    Action {
        run: match (upper.accumulator, d) {
            (true, _) => mac::<true> as Run,
            (_, 0) => mac_of_nothing as Run,
            _ => mac::<false> as Run,
        },
        word: op.0,
        d,
        s: place as u8,
        t: 0,
        more: op.fields() as u8,
    }
}

/// `clip`; `s`: where its flags are kept.
pub fn clip(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    flight.clip = (flight.clip << 6 | vu.reg.clipped(Word(action.word))) & 0xFF_FFFF;
    flight.clips[action.s as usize] = flight.clip;
}

// ---- lower instructions ----

fn simple<const KIND: u8>(vu: &mut Vu, _: &mut Flight, action: &Action) {
    vu.lower(KIND, Word(action.word));
}

/// The action for a lower instruction that `Vu::lower` does. `None`: it does nothing.
pub fn lower(kind: u8) -> Option<Run> {
    macro_rules! all {
        ($($kind:literal)*) => {
            match kind {
                $($kind => Some(simple::<$kind>),)*
                _ => None,
            }
        };
    }
    all!(192 193 196 197 200 201 48 49 50 52 53 112 113 116 117 118 119 124 125 126 127 128 129
        130 131 168 169)
}

/// A number for the I register.
pub fn number(vu: &mut Vu, _: &mut Flight, action: &Action) {
    vu.reg.i = action.word;
}

/// Decides a branch. `t` and `s`: the integer registers of which it sees the old value.
/// Its place is in `d` and `more`.
pub fn branch<const LEAVES: bool>(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let pc = u32::from(u16::from_le_bytes([action.d, action.more]));
    let old = u16::from_le_bytes([action.s, action.t]);
    let last = (vu.code.len() / 8 - 1) as u32;
    let goal = vu.branch(Word(action.word), pc, (old, flight.before));
    let goal = goal.map_or(NOWHERE, |goal| goal & last);
    if LEAVES {
        flight.goal = goal;
    } else {
        flight.taken = goal;
    }
}

/// Keeps an integer register's value for the branch after the next instruction.
pub fn before(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    flight.before = vu.reg.vi[action.d as usize & 15];
}

pub fn look_at_flags(vu: &mut Vu, _: &mut Flight, action: &Action) {
    let value = vu.look_at_flags(Word(action.word));
    if action.d != 0 {
        vu.reg.vi[action.d as usize & 15] = value;
    }
}

pub fn divide(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let op = Word(action.word);
    let (s, t) = (vu.reg.vf[op.fs()][op.fsf()], vu.reg.vf[op.ft()][op.ftf()]);
    (flight.q, flight.q_flags) = divided(op, s, t);
}

pub fn function(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let op = Word(action.word);
    flight.p = elementary(op, &vu.reg.vf[op.fs()]);
}

/// Those that `Vu::lower` does not know and that come seldom.
pub fn apart<const KIND: u8>(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let op = Word(action.word);
    match KIND {
        FCSET => {
            flight.clip = op.0 & 0xFF_FFFF;
            vu.reg.clip = flight.clip;
        }
        FSSET => vu.reg.status = vu.reg.status & 0x3F | op.flags() & status::STICKY,
        164 => {
            let value = [vu.reg.p; 4];
            vu.write_vector((op.ft() as u8, op.fields() as u8), &value);
        }
        _ => {
            let at = vu.reg.vi[op.is()];
            (flight.kick)(vu, (at, 0));
        }
    }
}

// ---- both halves write or read the same register ----

pub fn save(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    flight.old = vu.reg.vf[action.d as usize & 31];
}

/// The lower instruction finds the old value.
pub fn swap(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let value = &mut vu.reg.vf[action.d as usize & 31];
    flight.new = std::mem::replace(value, flight.old);
}

/// What the upper one wrote stays.
pub fn merge(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    put(
        &mut vu.reg.vf[action.d as usize & 31],
        action.more.into(),
        &flight.new,
    );
}

// ---- what shows late ----

pub fn land_q(vu: &mut Vu, flight: &mut Flight, _: &Action) {
    vu.reg.q = flight.q;
    vu.set_division(flight.q_flags);
}

pub fn land_p(vu: &mut Vu, flight: &mut Flight, _: &Action) {
    vu.reg.p = flight.p;
}

pub fn land_mac(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    let mac = flight.macs[action.s as usize];
    if vu.looks_at_mac {
        vu.reg.mac = mac;
    }
    if vu.looks_at_status {
        let now = status_of(mac);
        vu.reg.status = vu.reg.status & !3 | now | now << 6;
    }
}

pub fn land_clip(vu: &mut Vu, flight: &mut Flight, action: &Action) {
    vu.reg.clip = flight.clips[action.s as usize];
}

pub fn keep_mac(_: &mut Vu, flight: &mut Flight, action: &Action) {
    flight.macs[action.d as usize] = flight.macs[action.s as usize];
}

pub fn keep_clip(_: &mut Vu, flight: &mut Flight, action: &Action) {
    flight.clips[action.d as usize] = flight.clips[action.s as usize];
}
