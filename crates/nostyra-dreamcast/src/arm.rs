//! The sound chip's own processor, an ARM7DI: 32-bit instructions, no Thumb, one interrupt
//! line that is in use (FIQ).
//!
//! Time is counted in units, [`UNITS`] for each sample of the chip. A part of a sample that
//! was used too much is carried on, so it does not matter in how many pieces it runs.

use nostyra_core_kit::state_fields;

use crate::aica::{Chip, SoundRam, SOUND_RAM};

/// Units of time in a sample. An instruction takes one, and more if it uses memory. With 128
/// that is 5.6 million a second: the chip runs at 22.6 MHz and its memory is slow.
pub const UNITS: i32 = 128;

/// Addresses from here on are the chip's registers.
const REGISTERS: u32 = 0x0080_0000;

const N: u32 = 1 << 31;
const Z: u32 = 1 << 30;
const C: u32 = 1 << 29;
const V: u32 = 1 << 28;
const NO_IRQ: u32 = 1 << 7;
const NO_FIQ: u32 = 1 << 6;
const FIQ_MODE: u32 = 0x11;
const SUPERVISOR: u32 = 0x13;
const UNDEFINED: u32 = 0x1B;

/// For each condition, which of the 16 combinations of N, Z, C and V fulfil it.
const CONDITIONS: [u16; 16] = {
    let mut table = [0; 16];
    let mut flags = 0;
    while flags < 16 {
        let (n, z) = (flags & 8 != 0, flags & 4 != 0);
        let (c, v) = (flags & 2 != 0, flags & 1 != 0);
        let half = [z, c, n, v, c && !z, n == v, n == v && !z, true];
        let mut i = 0;
        while i < 8 {
            table[2 * i + !half[i] as usize] |= 1 << flags;
            i += 1;
        }
        flags += 1;
    }
    table
};

pub struct Arm {
    r: [u32; 16],
    /// Address of the next instruction. R15 is ahead of it while one runs.
    next: u32,
    cpsr: u32,
    /// R13 and R14 of each mode that is not in use, and all saved status words.
    banks: [[u32; 2]; 6],
    saved_status: [u32; 6],
    /// R8 to R12 of the other side: FIQ mode or all the others.
    high: [u32; 5],
    /// Units used too much.
    debt: i32,
    idle: Idle,
}
state_fields!(Arm: r, next, cpsr, banks, saved_status, high, debt);

/// The registers when a jump backwards was last taken. If all are the same again and nothing
/// was changed or could have changed, the program goes round until something happens.
#[derive(Default)]
struct Idle {
    at: u32,
    left: i32,
    r: [u32; 16],
    cpsr: u32,
    is_quiet: bool,
}

/// No instruction is at this address.
const NOWHERE: u32 = 1;

fn bank(status: u32) -> usize {
    match status & 0x1F {
        FIQ_MODE => 1,
        0x12 => 2,
        SUPERVISOR => 3,
        0x17 => 4,
        UNDEFINED => 5,
        _ => 0,
    }
}

/// What an instruction needs besides the registers.
struct Around<'a> {
    chip: &'a mut Chip,
    ram: &'a mut SoundRam,
    /// The sample at which this run ends, and the units until then.
    end: u64,
    left: i32,
}

impl Around<'_> {
    fn sample(&self) -> u64 {
        self.end - (self.left.max(0) as u64).div_ceil(UNITS as u64)
    }
}

impl Arm {
    pub fn new() -> Self {
        Self {
            r: [0; 16],
            next: 0,
            cpsr: SUPERVISOR | NO_IRQ | NO_FIQ,
            banks: [[0; 2]; 6],
            saved_status: [0; 6],
            high: [0; 5],
            debt: 0,
            idle: Idle::default(),
        }
    }

    /// Repairs what a damaged state may have put here. An instruction takes less than a sample.
    pub fn mend(&mut self) {
        self.debt = self.debt.clamp(0, UNITS);
    }

    /// Runs from sample `start` to `end`, or less far if timers were changed: then the chip has
    /// to plan again. Gives the sample that was reached.
    pub fn run(&mut self, chip: &mut Chip, ram: &mut SoundRam, start: u64, end: u64) -> u64 {
        let mut around = Around {
            chip,
            ram,
            end,
            left: (end - start) as i32 * UNITS - self.debt,
        };
        self.idle.at = NOWHERE;
        while around.left > 0 {
            if around.chip.wants_arm && self.cpsr & NO_FIQ == 0 {
                self.enter(FIQ_MODE, 0x1C, self.next.wrapping_add(4));
                self.cpsr |= NO_FIQ;
                around.left -= 3;
            }
            let at = self.next;
            let op = around.ram.word(at as usize & (SOUND_RAM - 4));
            self.next = at.wrapping_add(4);
            self.r[15] = at.wrapping_add(8);
            around.left -= 1;
            if CONDITIONS[op as usize >> 28] >> (self.cpsr >> 28) & 1 != 0 {
                self.execute(op, &mut around);
            }
            if std::mem::take(&mut around.chip.has_new_plan) {
                // Only to the end of this sample.
                let rest = around.left.max(0) / UNITS;
                around.left -= rest * UNITS;
                around.end -= rest as u64;
                self.idle.at = NOWHERE;
            }
        }
        self.debt = -around.left;
        around.end
    }

    fn set_status(&mut self, value: u32) {
        let (old, new) = (bank(self.cpsr), bank(value));
        if old != new {
            self.banks[old] = [self.r[13], self.r[14]];
            [self.r[13], self.r[14]] = self.banks[new];
            if old == 1 || new == 1 {
                self.r[8..13].swap_with_slice(&mut self.high);
            }
        }
        self.cpsr = value;
    }

    fn enter(&mut self, mode: u32, vector: u32, back: u32) {
        let old = self.cpsr;
        self.set_status(old & !0x1F | mode | NO_IRQ);
        self.saved_status[bank(mode)] = old;
        self.r[14] = back;
        self.next = vector;
        self.idle.is_quiet = false;
    }

    fn set_flags(&mut self, result: u32, carry: bool) {
        self.cpsr = self.cpsr & !(N | Z | C)
            | result & N
            | if result == 0 { Z } else { 0 }
            | if carry { C } else { 0 };
    }

    fn execute(&mut self, op: u32, around: &mut Around<'_>) {
        match op >> 25 & 7 {
            0 if op & 0x90 == 0x90 => match op >> 22 & 63 {
                0 if op & 0x60 == 0 => self.multiply(op, around),
                4 | 5 if op & 0x0FB0_0FF0 == 0x0100_0090 => self.swap(op, around),
                _ => self.undefined(),
            },
            0 | 1 => self.calculate(op, around),
            2 | 3 if op & 0x0200_0010 == 0x0200_0010 => self.undefined(),
            2 | 3 => self.load_or_store(op, around),
            4 => self.block(op, around),
            5 => self.branch(op, around),
            7 if op >> 24 & 1 != 0 => {
                let back = self.next;
                self.enter(SUPERVISOR, 8, back);
                around.left -= 2;
            }
            _ => self.undefined(),
        }
    }

    fn undefined(&mut self) {
        let back = self.next;
        self.enter(UNDEFINED, 4, back);
    }

    fn branch(&mut self, op: u32, around: &mut Around<'_>) {
        if op >> 24 & 1 != 0 {
            self.r[14] = self.next;
        }
        let at = self.next.wrapping_sub(4);
        self.next = self.r[15].wrapping_add(((op << 8) as i32 >> 6) as u32) & !3;
        around.left -= 2;
        if self.next > at {
            return;
        }
        let idle = &mut self.idle;
        if idle.at == at && idle.is_quiet && idle.cpsr == self.cpsr && idle.r == self.r {
            let period = idle.left - around.left;
            around.left -= around.left.max(0) / period * period;
        } else {
            (idle.at, idle.r, idle.cpsr) = (at, self.r, self.cpsr);
        }
        idle.left = around.left;
        idle.is_quiet = true;
    }

    /// The second operand of a calculation, and the carry that comes out of the shifter.
    fn operand(&self, op: u32) -> (u32, bool) {
        let carry = self.cpsr & C != 0;
        if op >> 25 & 1 != 0 {
            let turn = op >> 7 & 30;
            let value = (op & 0xFF).rotate_right(turn);
            return (value, if turn == 0 { carry } else { value >> 31 != 0 });
        }
        let value = self.r[op as usize & 15];
        let kind = op >> 5 & 3;
        if op >> 4 & 1 == 0 {
            return shift_by_number(kind, value, op >> 7 & 31, carry);
        }
        // The program counter is one further when a register says how far to shift.
        let value = value.wrapping_add(if op & 15 == 15 { 4 } else { 0 });
        match self.r[op as usize >> 8 & 15] & 0xFF {
            0 => (value, carry),
            count => shift_by_register(kind, value, count),
        }
    }

    fn calculate(&mut self, op: u32, around: &mut Around<'_>) {
        let sets_flags = op >> 20 & 1 != 0;
        let which = op >> 21 & 15;
        if !sets_flags && (8..12).contains(&which) {
            return self.move_status(op);
        }
        let (b, shifter_carry) = self.operand(op);
        let is_shifted_by_register = op >> 25 & 1 == 0 && op >> 4 & 1 != 0;
        let n = op as usize >> 16 & 15;
        let a = self.r[n].wrapping_add(if n == 15 && is_shifted_by_register {
            4
        } else {
            0
        });
        let carry = u32::from(self.cpsr & C != 0);
        let mut overflow = None;
        let mut add = |a: u32, b: u32, carry: u32| {
            let sum = u64::from(a) + u64::from(b) + u64::from(carry);
            let result = sum as u32;
            overflow = Some((a ^ result) & (b ^ result) & N != 0);
            (result, sum >> 32 != 0)
        };
        let (result, carry) = match which {
            0 | 8 => (a & b, shifter_carry),
            1 | 9 => (a ^ b, shifter_carry),
            2 | 10 => add(a, !b, 1),
            3 => add(b, !a, 1),
            4 | 11 => add(a, b, 0),
            5 => add(a, b, carry),
            6 => add(a, !b, carry),
            7 => add(b, !a, carry),
            12 => (a | b, shifter_carry),
            13 => (b, shifter_carry),
            14 => (a & !b, shifter_carry),
            _ => (!b, shifter_carry),
        };
        let d = op as usize >> 12 & 15;
        if sets_flags {
            if d == 15 {
                // The status from before the interrupt comes back.
                let old = self.saved_status[bank(self.cpsr)];
                self.set_status(old);
            } else {
                self.set_flags(result, carry);
                if let Some(overflow) = overflow {
                    self.cpsr = self.cpsr & !V | if overflow { V } else { 0 };
                }
            }
        }
        if !(8..12).contains(&which) {
            self.set(d, result, around);
        }
    }

    /// A register gets a value. That may be a jump.
    fn set(&mut self, d: usize, value: u32, around: &mut Around<'_>) {
        if d == 15 {
            self.next = value & !3;
            around.left -= 2;
        } else {
            self.r[d] = value;
        }
    }

    fn move_status(&mut self, op: u32) {
        let of_mode = op >> 22 & 1 != 0;
        let own = bank(self.cpsr);
        if op >> 21 & 1 == 0 {
            let value = if of_mode {
                self.saved_status[own]
            } else {
                self.cpsr
            };
            if op >> 12 & 15 != 15 {
                self.r[op as usize >> 12 & 15] = value;
            }
            return;
        }
        let value = if op >> 25 & 1 != 0 {
            (op & 0xFF).rotate_right(op >> 7 & 30)
        } else {
            self.r[op as usize & 15]
        };
        let mask = if op >> 16 & 1 != 0 { 0xFF } else { 0 }
            | if op >> 19 & 1 != 0 { 0xF000_0000 } else { 0 };
        if of_mode {
            self.saved_status[own] = self.saved_status[own] & !mask | value & mask;
        } else {
            self.set_status(self.cpsr & !mask | value & mask);
        }
    }

    fn multiply(&mut self, op: u32, around: &mut Around<'_>) {
        let register = |at: u32| self.r[op as usize >> at & 15];
        let mut result = register(0).wrapping_mul(register(8));
        if op >> 21 & 1 != 0 {
            result = result.wrapping_add(register(12));
        }
        around.left -= 2;
        self.set(op as usize >> 16 & 15, result, around);
        if op >> 20 & 1 != 0 {
            self.set_flags(result, self.cpsr & C != 0);
        }
    }

    /// Memory that the effects of the chip write to changes by itself.
    #[inline(always)]
    fn look(&mut self, place: usize, around: &mut Around<'_>) {
        let sample = around.sample();
        if around.chip.before_load(around.ram, place, sample) {
            self.idle.is_quiet = false;
        }
    }

    fn load(&mut self, address: u32, is_byte: bool, around: &mut Around<'_>) -> u32 {
        around.left -= 2;
        if address >= REGISTERS {
            let sample = around.sample();
            self.idle.is_quiet &= !Chip::changes_by_itself(address & 0xFFFC);
            let word = around.chip.read(around.ram, address & 0xFFFC, sample);
            let word = word.rotate_right(8 * (address & 3));
            return if is_byte { word & 0xFF } else { word };
        }
        let place = address as usize & (SOUND_RAM - 1);
        self.look(place, around);
        if is_byte {
            around.ram.0[place].into()
        } else {
            around.ram.word(place & !3).rotate_right(8 * (address & 3))
        }
    }

    fn store(&mut self, address: u32, is_byte: bool, value: u32, around: &mut Around<'_>) {
        around.left -= 1;
        if address >= REGISTERS {
            let sample = around.sample();
            self.idle.is_quiet = false;
            let offset = address & 0xFFFC;
            if !is_byte {
                around.chip.write(around.ram, offset, value, 0xFFFF, sample);
            } else if address & 2 == 0 {
                let shift = 8 * (address & 1);
                let (value, mask) = ((value & 0xFF) << shift, 0xFF << shift);
                around.chip.write(around.ram, offset, value, mask, sample);
            }
            return;
        }
        let place = address as usize & (SOUND_RAM - 1);
        self.look(place, around);
        let sample = around.sample();
        if is_byte {
            if around.ram.0[place] != value as u8 {
                self.idle.is_quiet = false;
                around.chip.before_store(around.ram, place, sample);
                around.ram.0[place] = value as u8;
            }
        } else if around.ram.word(place & !3) != value {
            self.idle.is_quiet = false;
            around.chip.before_store(around.ram, place, sample);
            around.ram.0[place & !3..][..4].copy_from_slice(&value.to_le_bytes());
        }
    }

    fn swap(&mut self, op: u32, around: &mut Around<'_>) {
        let is_byte = op >> 22 & 1 != 0;
        let address = self.r[op as usize >> 16 & 15];
        let old = self.load(address, is_byte, around);
        self.store(address, is_byte, self.r[op as usize & 15], around);
        self.set(op as usize >> 12 & 15, old, around);
    }

    fn load_or_store(&mut self, op: u32, around: &mut Around<'_>) {
        let bit = |at: u32| op >> at & 1 != 0;
        let (n, d) = (op as usize >> 16 & 15, op as usize >> 12 & 15);
        let offset = if bit(25) {
            let carry = self.cpsr & C != 0;
            let value = self.r[op as usize & 15];
            shift_by_number(op >> 5 & 3, value, op >> 7 & 31, carry).0
        } else {
            op & 0xFFF
        };
        let base = self.r[n];
        let moved = if bit(23) {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let is_before = bit(24);
        let address = if is_before { moved } else { base };
        let writes_back = !is_before || bit(21);
        if bit(20) {
            let value = self.load(address, bit(22), around);
            if writes_back && n != 15 {
                self.r[n] = moved;
            }
            self.set(d, value, around);
        } else {
            let value = self.r[d].wrapping_add(if d == 15 { 4 } else { 0 });
            self.store(address, bit(22), value, around);
            if writes_back && n != 15 {
                self.r[n] = moved;
            }
        }
    }

    /// Several registers at once, the lowest one at the lowest address.
    fn block(&mut self, op: u32, around: &mut Around<'_>) {
        let bit = |at: u32| op >> at & 1 != 0;
        let list = op & 0xFFFF;
        let n = op as usize >> 16 & 15;
        let size = list.count_ones() * 4;
        let base = self.r[n];
        let (is_before, goes_up, is_load) = (bit(24), bit(23), bit(20));
        let moved = if goes_up {
            base.wrapping_add(size)
        } else {
            base.wrapping_sub(size)
        };
        let mut address = if goes_up { base } else { moved } & !3;
        if is_before == goes_up {
            address = address.wrapping_add(4);
        }
        // With this bit, the registers are those of the user, or the old status comes back.
        let restores = bit(22) && is_load && list >> 15 != 0;
        let status = self.cpsr;
        if bit(22) && !restores {
            self.set_status(status & !0x1F | 0x10);
        }
        if is_load && bit(21) {
            self.r[n] = moved;
        }
        let mut is_first = true;
        for i in (0..16).filter(|i| list >> i & 1 != 0) {
            if is_load {
                let value = self.load(address, false, around);
                around.left += 1;
                self.set(i, value, around);
            } else {
                let value = self.r[i].wrapping_add(if i == 15 { 4 } else { 0 });
                self.store(address, false, value, around);
                if std::mem::take(&mut is_first) && bit(21) {
                    self.r[n] = moved;
                }
            }
            address = address.wrapping_add(4);
        }
        if restores {
            let old = self.saved_status[bank(status)];
            self.set_status(old);
        } else if bit(22) {
            self.set_status(status);
        }
    }
}

fn shift_by_number(kind: u32, value: u32, count: u32, carry: bool) -> (u32, bool) {
    match (kind, count) {
        (0, 0) => (value, carry),
        (3, 0) => (value >> 1 | u32::from(carry) << 31, value & 1 != 0),
        (_, 0) => shift_by_register(kind, value, 32),
        _ => shift_by_register(kind, value, count),
    }
}

/// `count` is not 0.
fn shift_by_register(kind: u32, value: u32, count: u32) -> (u32, bool) {
    let last_out = |at: u32| value >> (at & 31) & 1 != 0;
    match kind {
        0 => match count {
            1..32 => (value << count, last_out(32 - count)),
            32 => (0, last_out(0)),
            _ => (0, false),
        },
        1 => match count {
            1..32 => (value >> count, last_out(count - 1)),
            32 => (0, last_out(31)),
            _ => (0, false),
        },
        2 => {
            let count = count.min(32);
            let result = (value as i32 >> count.min(31)) as u32;
            (result, last_out(count - 1))
        }
        _ => (
            value.rotate_right(count & 31),
            last_out(count.wrapping_sub(1)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A damaged state may say that it has worked for years in advance, or the opposite.
    #[test]
    fn any_debt_is_paid_soon() {
        for debt in [i32::MIN, -1, 0, UNITS, i32::MAX] {
            let mut aica = crate::aica::Aica::new();
            aica.write(0x2C00, 4, 0, 0);
            aica.arm.debt = debt;
            aica.after_loading(0);
            aica.finish(crate::bus::CLOCK / 44_100 * 10);
            assert!(aica.arm.next >= 8 * UNITS as u32, "{debt}");
        }
    }
}
