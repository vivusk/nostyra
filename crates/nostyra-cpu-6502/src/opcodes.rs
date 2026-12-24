//! One instruction: the opcode table.

use crate::addressing::Use;
use crate::cpu::STOPPED;
use crate::{Bus, Cpu};

impl Cpu {
    /// Runs one instruction and returns the clock at its end.
    #[inline(always)]
    pub(crate) fn step<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        let word = bus.code(self.pc);
        let byte = (word >> 8) as u8;

        // The operand's place for each addressing mode: (address, clock of the access).
        macro_rules! place {
            (abs, $usage:expr) => {
                self.absolute(word, clock)
            };
            (abx, $usage:expr) => {
                self.absolute_indexed(bus, word, self.x, clock, $usage)
            };
            (aby, $usage:expr) => {
                self.absolute_indexed(bus, word, self.y, clock, $usage)
            };
            (izx, $usage:expr) => {
                self.indexed_indirect(bus, word, clock)
            };
            (izy, $usage:expr) => {
                self.indirect_indexed(bus, word, clock, $usage)
            };
        }
        // The same in the zero page, which has accesses of its own.
        macro_rules! zero_place {
            (zp) => {
                (byte, clock + 3)
            };
            (zpx) => {
                (byte.wrapping_add(self.x), clock + 4)
            };
            (zpy) => {
                (byte.wrapping_add(self.y), clock + 4)
            };
        }
        macro_rules! load {
            (imm) => {{
                self.pc = self.pc.wrapping_add(2);
                (byte, clock + 2)
            }};
            (zp) => { load!(@zero zp) };
            (zpx) => { load!(@zero zpx) };
            (zpy) => { load!(@zero zpy) };
            (@zero $mode:ident) => {{
                self.pc = self.pc.wrapping_add(2);
                let (address, clock) = zero_place!($mode);
                (bus.read_zero_page(address, clock), clock)
            }};
            ($mode:ident) => {{
                let (address, clock) = place!($mode, Use::Load);
                (bus.read(address, clock), clock)
            }};
        }
        // An instruction that takes a value: `op!(adc::<B>, abx)`, `op!(cmp a, zp)`.
        macro_rules! op {
            (cmp $register:ident, $mode:ident) => {{
                let (value, clock) = load!($mode);
                self.compare(self.$register, value);
                clock
            }};
            ($apply:ident $(::<$bus:ident>)?, $mode:ident) => {{
                let (value, clock) = load!($mode);
                self.$apply$(::<$bus>)?(value);
                clock
            }};
        }
        macro_rules! store {
            ($value:expr, zp) => { store!(@zero $value, zp) };
            ($value:expr, zpx) => { store!(@zero $value, zpx) };
            ($value:expr, zpy) => { store!(@zero $value, zpy) };
            (@zero $value:expr, $mode:ident) => {{
                self.pc = self.pc.wrapping_add(2);
                let (address, clock) = zero_place!($mode);
                bus.write_zero_page(address, $value, clock)
            }};
            ($value:expr, $mode:ident) => {{
                let (address, clock) = place!($mode, Use::Other);
                bus.write(address, $value, clock)
            }};
        }
        // Read, change, write back.
        macro_rules! modify {
            ($change:ident, zp) => { modify!(@zero $change, zp) };
            ($change:ident, zpx) => { modify!(@zero $change, zpx) };
            (@zero $change:ident, $mode:ident) => {{
                self.pc = self.pc.wrapping_add(2);
                let (address, clock) = zero_place!($mode);
                let value = bus.read_zero_page(address, clock);
                let value = self.$change(value);
                bus.write_zero_page(address, value, clock + 2)
            }};
            ($change:ident, $mode:ident) => {{
                let (address, clock) = place!($mode, Use::Other);
                let value = bus.read(address, clock);
                let clock = bus.dummy_write(address, value, clock + 1);
                let value = self.$change(value);
                bus.write(address, value, clock + 1)
            }};
        }
        // The same for undocumented instructions that then use the result on A.
        macro_rules! modify_then {
            ($change:ident, $apply:ident $(::<$bus:ident>)?, $mode:ident) => {{
                let clock = modify!($change, $mode);
                self.$apply$(::<$bus>)?(self.zero);
                clock
            }};
        }
        macro_rules! implied {
            ($body:expr) => {{
                self.pc = self.pc.wrapping_add(1);
                $body;
                clock + 2
            }};
        }

        match word as u8 {
            0x00 => self.brk(bus, clock),
            0x01 => op!(ora, izx),
            0x03 => modify_then!(asl, ora, izx),
            0x05 => op!(ora, zp),
            0x06 => modify!(asl, zp),
            0x07 => modify_then!(asl, ora, zp),
            0x08 => {
                self.pc = self.pc.wrapping_add(1);
                self.php(bus, clock)
            }
            0x09 => op!(ora, imm),
            0x0A => implied!(self.a = self.asl(self.a)),
            0x0B | 0x2B => op!(anc, imm),
            0x0D => op!(ora, abs),
            0x0E => modify!(asl, abs),
            0x0F => modify_then!(asl, ora, abs),
            0x10 => self.branch(bus, word, self.negative & 0x80 == 0, clock),
            0x11 => op!(ora, izy),
            0x13 => modify_then!(asl, ora, izy),
            0x15 => op!(ora, zpx),
            0x16 => modify!(asl, zpx),
            0x17 => modify_then!(asl, ora, zpx),
            0x18 => implied!(self.carry = 0),
            0x19 => op!(ora, aby),
            0x1B => modify_then!(asl, ora, aby),
            0x1D => op!(ora, abx),
            0x1E => modify!(asl, abx),
            0x1F => modify_then!(asl, ora, abx),
            0x20 => {
                self.push_word(bus, self.pc.wrapping_add(2), clock + 4);
                self.pc = (word >> 8) as u16;
                clock + 6
            }
            0x21 => op!(and, izx),
            0x23 => modify_then!(rol, and, izx),
            0x24 => op!(bit, zp),
            0x25 => op!(and, zp),
            0x26 => modify!(rol, zp),
            0x27 => modify_then!(rol, and, zp),
            0x28 => {
                self.pc = self.pc.wrapping_add(1);
                self.plp(bus, clock)
            }
            0x29 => op!(and, imm),
            0x2A => implied!(self.a = self.rol(self.a)),
            0x2C => op!(bit, abs),
            0x2D => op!(and, abs),
            0x2E => modify!(rol, abs),
            0x2F => modify_then!(rol, and, abs),
            0x30 => self.branch(bus, word, self.negative & 0x80 != 0, clock),
            0x31 => op!(and, izy),
            0x33 => modify_then!(rol, and, izy),
            0x35 => op!(and, zpx),
            0x36 => modify!(rol, zpx),
            0x37 => modify_then!(rol, and, zpx),
            0x38 => implied!(self.carry = 1),
            0x39 => op!(and, aby),
            0x3B => modify_then!(rol, and, aby),
            0x3D => op!(and, abx),
            0x3E => modify!(rol, abx),
            0x3F => modify_then!(rol, and, abx),
            0x40 => self.rti(bus, clock),
            0x41 => op!(eor, izx),
            0x43 => modify_then!(lsr, eor, izx),
            0x45 => op!(eor, zp),
            0x46 => modify!(lsr, zp),
            0x47 => modify_then!(lsr, eor, zp),
            0x48 => {
                self.pc = self.pc.wrapping_add(1);
                self.push(bus, self.a, clock + 3);
                clock + 3
            }
            0x49 => op!(eor, imm),
            0x4A => implied!(self.a = self.lsr(self.a)),
            0x4B => op!(alr, imm),
            0x4C => self.jump(bus, (word >> 8) as u16, clock + 3),
            0x4D => op!(eor, abs),
            0x4E => modify!(lsr, abs),
            0x4F => modify_then!(lsr, eor, abs),
            0x50 => self.branch(bus, word, !self.overflow, clock),
            0x51 => op!(eor, izy),
            0x53 => modify_then!(lsr, eor, izy),
            0x55 => op!(eor, zpx),
            0x56 => modify!(lsr, zpx),
            0x57 => modify_then!(lsr, eor, zpx),
            0x58 => {
                self.pc = self.pc.wrapping_add(1);
                if std::mem::take(&mut self.irq_off) {
                    bus.irq_enabled(clock + 2, true);
                }
                clock + 2
            }
            0x59 => op!(eor, aby),
            0x5B => modify_then!(lsr, eor, aby),
            0x5D => op!(eor, abx),
            0x5E => modify!(lsr, abx),
            0x5F => modify_then!(lsr, eor, abx),
            0x60 => {
                self.pc = self.pull_word(bus, clock + 4).wrapping_add(1);
                clock + 6
            }
            0x61 => op!(adc::<B>, izx),
            0x63 => modify_then!(ror, adc::<B>, izx),
            0x65 => op!(adc::<B>, zp),
            0x66 => modify!(ror, zp),
            0x67 => modify_then!(ror, adc::<B>, zp),
            0x68 => {
                self.pc = self.pc.wrapping_add(1);
                let value = self.pull(bus, clock + 4);
                self.lda(value);
                clock + 4
            }
            0x69 => op!(adc::<B>, imm),
            0x6A => implied!(self.a = self.ror(self.a)),
            0x6B => op!(arr::<B>, imm),
            0x6C => self.jump_indirect(bus, word, clock),
            0x6D => op!(adc::<B>, abs),
            0x6E => modify!(ror, abs),
            0x6F => modify_then!(ror, adc::<B>, abs),
            0x70 => self.branch(bus, word, self.overflow, clock),
            0x71 => op!(adc::<B>, izy),
            0x73 => modify_then!(ror, adc::<B>, izy),
            0x75 => op!(adc::<B>, zpx),
            0x76 => modify!(ror, zpx),
            0x77 => modify_then!(ror, adc::<B>, zpx),
            0x78 => {
                self.pc = self.pc.wrapping_add(1);
                if !std::mem::replace(&mut self.irq_off, true) {
                    bus.irq_disabled(clock + 2);
                }
                clock + 2
            }
            0x79 => op!(adc::<B>, aby),
            0x7B => modify_then!(ror, adc::<B>, aby),
            0x7D => op!(adc::<B>, abx),
            0x7E => modify!(ror, abx),
            0x7F => modify_then!(ror, adc::<B>, abx),
            0x81 => store!(self.a, izx),
            0x83 => store!(self.a & self.x, izx),
            0x84 => store!(self.y, zp),
            0x85 => store!(self.a, zp),
            0x86 => store!(self.x, zp),
            0x87 => store!(self.a & self.x, zp),
            0x88 => implied!(self.y = self.dec(self.y)),
            0x8A => implied!(self.lda(self.x)),
            0x8B => op!(ane, imm),
            0x8C => store!(self.y, abs),
            0x8D => store!(self.a, abs),
            0x8E => store!(self.x, abs),
            0x8F => store!(self.a & self.x, abs),
            0x90 => self.branch(bus, word, self.carry == 0, clock),
            0x91 => store!(self.a, izy),
            0x93 => {
                let base_high = {
                    let at = byte.wrapping_add(1);
                    bus.read_zero_page(at, clock + 4)
                };
                let place = place!(izy, Use::Other);
                self.store_and_high(bus, self.a & self.x, base_high, place)
            }
            0x94 => store!(self.y, zpx),
            0x95 => store!(self.a, zpx),
            0x96 => store!(self.x, zpy),
            0x97 => store!(self.a & self.x, zpy),
            0x98 => implied!(self.lda(self.y)),
            0x99 => store!(self.a, aby),
            0x9A => implied!(self.s = self.x),
            0x9B => {
                self.s = self.a & self.x;
                let place = place!(aby, Use::Other);
                self.store_and_high(bus, self.s, (word >> 16) as u8, place)
            }
            0x9C => {
                let place = place!(abx, Use::Other);
                self.store_and_high(bus, self.y, (word >> 16) as u8, place)
            }
            0x9D => store!(self.a, abx),
            0x9E => {
                let place = place!(aby, Use::Other);
                self.store_and_high(bus, self.x, (word >> 16) as u8, place)
            }
            0x9F => {
                let place = place!(aby, Use::Other);
                self.store_and_high(bus, self.a & self.x, (word >> 16) as u8, place)
            }
            0xA0 => op!(ldy, imm),
            0xA1 => op!(lda, izx),
            0xA2 => op!(ldx, imm),
            0xA3 => op!(lax, izx),
            0xA4 => op!(ldy, zp),
            0xA5 => op!(lda, zp),
            0xA6 => op!(ldx, zp),
            0xA7 => op!(lax, zp),
            0xA8 => implied!(self.ldy(self.a)),
            0xA9 => op!(lda, imm),
            0xAA => implied!(self.ldx(self.a)),
            0xAB => op!(lax, imm),
            0xAC => op!(ldy, abs),
            0xAD => op!(lda, abs),
            0xAE => op!(ldx, abs),
            0xAF => op!(lax, abs),
            0xB0 => self.branch(bus, word, self.carry != 0, clock),
            0xB1 => op!(lda, izy),
            0xB3 => op!(lax, izy),
            0xB4 => op!(ldy, zpx),
            0xB5 => op!(lda, zpx),
            0xB6 => op!(ldx, zpy),
            0xB7 => op!(lax, zpy),
            0xB8 => implied!(self.overflow = false),
            0xB9 => op!(lda, aby),
            0xBA => implied!(self.ldx(self.s)),
            0xBB => op!(las, aby),
            0xBC => op!(ldy, abx),
            0xBD => op!(lda, abx),
            0xBE => op!(ldx, aby),
            0xBF => op!(lax, aby),
            0xC0 => op!(cmp y, imm),
            0xC1 => op!(cmp a, izx),
            0xC3 => modify_then!(dec, cmp, izx),
            0xC4 => op!(cmp y, zp),
            0xC5 => op!(cmp a, zp),
            0xC6 => modify!(dec, zp),
            0xC7 => modify_then!(dec, cmp, zp),
            0xC8 => implied!(self.y = self.inc(self.y)),
            0xC9 => op!(cmp a, imm),
            0xCA => implied!(self.x = self.dec(self.x)),
            0xCB => op!(sbx, imm),
            0xCC => op!(cmp y, abs),
            0xCD => op!(cmp a, abs),
            0xCE => modify!(dec, abs),
            0xCF => modify_then!(dec, cmp, abs),
            0xD0 => self.branch(bus, word, self.zero != 0, clock),
            0xD1 => op!(cmp a, izy),
            0xD3 => modify_then!(dec, cmp, izy),
            0xD5 => op!(cmp a, zpx),
            0xD6 => modify!(dec, zpx),
            0xD7 => modify_then!(dec, cmp, zpx),
            0xD8 => implied!(self.decimal = false),
            0xD9 => op!(cmp a, aby),
            0xDB => modify_then!(dec, cmp, aby),
            0xDD => op!(cmp a, abx),
            0xDE => modify!(dec, abx),
            0xDF => modify_then!(dec, cmp, abx),
            0xE0 => op!(cmp x, imm),
            0xE1 => op!(sbc::<B>, izx),
            0xE3 => modify_then!(inc, sbc::<B>, izx),
            0xE4 => op!(cmp x, zp),
            0xE5 => op!(sbc::<B>, zp),
            0xE6 => modify!(inc, zp),
            0xE7 => modify_then!(inc, sbc::<B>, zp),
            0xE8 => implied!(self.x = self.inc(self.x)),
            0xE9 | 0xEB => op!(sbc::<B>, imm),
            0xEC => op!(cmp x, abs),
            0xED => op!(sbc::<B>, abs),
            0xEE => modify!(inc, abs),
            0xEF => modify_then!(inc, sbc::<B>, abs),
            0xF0 => self.branch(bus, word, self.zero == 0, clock),
            0xF1 => op!(sbc::<B>, izy),
            0xF3 => modify_then!(inc, sbc::<B>, izy),
            0xF5 => op!(sbc::<B>, zpx),
            0xF6 => modify!(inc, zpx),
            0xF7 => modify_then!(inc, sbc::<B>, zpx),
            0xF8 => implied!(self.decimal = true),
            0xF9 => op!(sbc::<B>, aby),
            0xFB => modify_then!(inc, sbc::<B>, aby),
            0xFD => op!(sbc::<B>, abx),
            0xFE => modify!(inc, abx),
            0xFF => modify_then!(inc, sbc::<B>, abx),
            // NOPs of all lengths; those with an operand read it.
            0x1A | 0x3A | 0x5A | 0x7A | 0xDA | 0xEA | 0xFA => {
                self.pc = self.pc.wrapping_add(1);
                clock + 2
            }
            0x80 | 0x82 | 0x89 | 0xC2 | 0xE2 => load!(imm).1,
            0x04 | 0x44 | 0x64 => load!(zp).1,
            0x14 | 0x34 | 0x54 | 0x74 | 0xD4 | 0xF4 => load!(zpx).1,
            0x0C => load!(abs).1,
            0x1C | 0x3C | 0x5C | 0x7C | 0xDC | 0xFC => load!(abx).1,
            // These stop the chip until a reset, so the time just passes.
            0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => {
                self.carry |= STOPPED;
                bus.deadline().max(clock + 1)
            }
        }
    }
}
