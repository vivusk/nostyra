//! 65816 instruction decoder, compiled once per accumulator / index width so the width
//! checks vanish from the hot path.

use crate::processor::{Bus, Processor};

impl<B: Bus> Processor<B> {
    /// Runs instructions until the next event, or until the register widths change.
    pub(crate) fn run_instructions<const M8: bool, const X8: bool>(&mut self) {
        while self.clock < self.next_event && self.cpu.m8 == M8 && self.cpu.x8 == X8 {
            self.load_instruction();
            let opcode = self.fetch8();
            self.execute::<M8, X8>(opcode);
        }
    }

    #[inline(always)]
    fn execute<const M8: bool, const X8: bool>(&mut self, opcode: u8) {
        macro_rules! read {
            ($op:ident, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                let value = self.load::<M8>(addr);
                self.$op::<M8>(value);
            }};
        }
        macro_rules! store {
            ($value:expr, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                self.store::<M8>(addr, $value);
            }};
        }
        macro_rules! modify {
            ($op:ident, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                self.modify::<M8>(addr, Self::$op::<M8>);
            }};
        }
        macro_rules! load_index {
            ($register:ident, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                let value = self.load::<X8>(addr);
                self.cpu.$register = self.index::<X8>(value);
            }};
        }
        macro_rules! store_index {
            ($register:ident, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                self.store::<X8>(addr, self.cpu.$register);
            }};
        }
        macro_rules! compare_index {
            ($register:ident, $($mode:tt)+) => {{
                let addr = self.$($mode)+;
                let value = self.load::<X8>(addr);
                self.compare::<X8>(self.cpu.$register, value);
            }};
        }
        macro_rules! implied {
            ($body:expr) => {{
                self.clock += B::INTERNAL;
                $body
            }};
        }
        match opcode {
            0x01 => read!(ora, at_ind_x()),
            0x03 => read!(ora, at_stack()),
            0x05 => read!(ora, at_dp()),
            0x07 => read!(ora, at_ind_long()),
            0x0D => read!(ora, at_abs()),
            0x0F => read!(ora, at_long()),
            0x11 => read!(ora, at_ind_y::<X8, false>()),
            0x12 => read!(ora, at_ind()),
            0x13 => read!(ora, at_stack_ind_y()),
            0x15 => read!(ora, at_dp_x()),
            0x17 => read!(ora, at_ind_long_y()),
            0x19 => read!(ora, at_abs_y::<X8, false>()),
            0x1D => read!(ora, at_abs_x::<X8, false>()),
            0x1F => read!(ora, at_long_x()),
            0x09 => {
                let value = self.immediate::<M8>();
                self.ora::<M8>(value);
            }
            0x21 => read!(and, at_ind_x()),
            0x23 => read!(and, at_stack()),
            0x25 => read!(and, at_dp()),
            0x27 => read!(and, at_ind_long()),
            0x2D => read!(and, at_abs()),
            0x2F => read!(and, at_long()),
            0x31 => read!(and, at_ind_y::<X8, false>()),
            0x32 => read!(and, at_ind()),
            0x33 => read!(and, at_stack_ind_y()),
            0x35 => read!(and, at_dp_x()),
            0x37 => read!(and, at_ind_long_y()),
            0x39 => read!(and, at_abs_y::<X8, false>()),
            0x3D => read!(and, at_abs_x::<X8, false>()),
            0x3F => read!(and, at_long_x()),
            0x29 => {
                let value = self.immediate::<M8>();
                self.and::<M8>(value);
            }
            0x41 => read!(eor, at_ind_x()),
            0x43 => read!(eor, at_stack()),
            0x45 => read!(eor, at_dp()),
            0x47 => read!(eor, at_ind_long()),
            0x4D => read!(eor, at_abs()),
            0x4F => read!(eor, at_long()),
            0x51 => read!(eor, at_ind_y::<X8, false>()),
            0x52 => read!(eor, at_ind()),
            0x53 => read!(eor, at_stack_ind_y()),
            0x55 => read!(eor, at_dp_x()),
            0x57 => read!(eor, at_ind_long_y()),
            0x59 => read!(eor, at_abs_y::<X8, false>()),
            0x5D => read!(eor, at_abs_x::<X8, false>()),
            0x5F => read!(eor, at_long_x()),
            0x49 => {
                let value = self.immediate::<M8>();
                self.eor::<M8>(value);
            }
            0x61 => read!(adc, at_ind_x()),
            0x63 => read!(adc, at_stack()),
            0x65 => read!(adc, at_dp()),
            0x67 => read!(adc, at_ind_long()),
            0x6D => read!(adc, at_abs()),
            0x6F => read!(adc, at_long()),
            0x71 => read!(adc, at_ind_y::<X8, false>()),
            0x72 => read!(adc, at_ind()),
            0x73 => read!(adc, at_stack_ind_y()),
            0x75 => read!(adc, at_dp_x()),
            0x77 => read!(adc, at_ind_long_y()),
            0x79 => read!(adc, at_abs_y::<X8, false>()),
            0x7D => read!(adc, at_abs_x::<X8, false>()),
            0x7F => read!(adc, at_long_x()),
            0x69 => {
                let value = self.immediate::<M8>();
                self.adc::<M8>(value);
            }
            0x81 => store!(self.cpu.a, at_ind_x()),
            0x83 => store!(self.cpu.a, at_stack()),
            0x85 => store!(self.cpu.a, at_dp()),
            0x87 => store!(self.cpu.a, at_ind_long()),
            0x8D => store!(self.cpu.a, at_abs()),
            0x8F => store!(self.cpu.a, at_long()),
            0x91 => store!(self.cpu.a, at_ind_y::<X8, true>()),
            0x92 => store!(self.cpu.a, at_ind()),
            0x93 => store!(self.cpu.a, at_stack_ind_y()),
            0x95 => store!(self.cpu.a, at_dp_x()),
            0x97 => store!(self.cpu.a, at_ind_long_y()),
            0x99 => store!(self.cpu.a, at_abs_y::<X8, true>()),
            0x9D => store!(self.cpu.a, at_abs_x::<X8, true>()),
            0x9F => store!(self.cpu.a, at_long_x()),
            0xA1 => read!(lda, at_ind_x()),
            0xA3 => read!(lda, at_stack()),
            0xA5 => read!(lda, at_dp()),
            0xA7 => read!(lda, at_ind_long()),
            0xAD => read!(lda, at_abs()),
            0xAF => read!(lda, at_long()),
            0xB1 => read!(lda, at_ind_y::<X8, false>()),
            0xB2 => read!(lda, at_ind()),
            0xB3 => read!(lda, at_stack_ind_y()),
            0xB5 => read!(lda, at_dp_x()),
            0xB7 => read!(lda, at_ind_long_y()),
            0xB9 => read!(lda, at_abs_y::<X8, false>()),
            0xBD => read!(lda, at_abs_x::<X8, false>()),
            0xBF => read!(lda, at_long_x()),
            0xA9 => {
                let value = self.immediate::<M8>();
                self.lda::<M8>(value);
            }
            0xC1 => read!(cmp, at_ind_x()),
            0xC3 => read!(cmp, at_stack()),
            0xC5 => read!(cmp, at_dp()),
            0xC7 => read!(cmp, at_ind_long()),
            0xCD => read!(cmp, at_abs()),
            0xCF => read!(cmp, at_long()),
            0xD1 => read!(cmp, at_ind_y::<X8, false>()),
            0xD2 => read!(cmp, at_ind()),
            0xD3 => read!(cmp, at_stack_ind_y()),
            0xD5 => read!(cmp, at_dp_x()),
            0xD7 => read!(cmp, at_ind_long_y()),
            0xD9 => read!(cmp, at_abs_y::<X8, false>()),
            0xDD => read!(cmp, at_abs_x::<X8, false>()),
            0xDF => read!(cmp, at_long_x()),
            0xC9 => {
                let value = self.immediate::<M8>();
                self.cmp::<M8>(value);
            }
            0xE1 => read!(sbc, at_ind_x()),
            0xE3 => read!(sbc, at_stack()),
            0xE5 => read!(sbc, at_dp()),
            0xE7 => read!(sbc, at_ind_long()),
            0xED => read!(sbc, at_abs()),
            0xEF => read!(sbc, at_long()),
            0xF1 => read!(sbc, at_ind_y::<X8, false>()),
            0xF2 => read!(sbc, at_ind()),
            0xF3 => read!(sbc, at_stack_ind_y()),
            0xF5 => read!(sbc, at_dp_x()),
            0xF7 => read!(sbc, at_ind_long_y()),
            0xF9 => read!(sbc, at_abs_y::<X8, false>()),
            0xFD => read!(sbc, at_abs_x::<X8, false>()),
            0xFF => read!(sbc, at_long_x()),
            0xE9 => {
                let value = self.immediate::<M8>();
                self.sbc::<M8>(value);
            }

            0x06 => modify!(asl, at_dp()),
            0x0E => modify!(asl, at_abs()),
            0x16 => modify!(asl, at_dp_x()),
            0x1E => modify!(asl, at_abs_x::<X8, true>()),
            0x26 => modify!(rol, at_dp()),
            0x2E => modify!(rol, at_abs()),
            0x36 => modify!(rol, at_dp_x()),
            0x3E => modify!(rol, at_abs_x::<X8, true>()),
            0x46 => modify!(lsr, at_dp()),
            0x4E => modify!(lsr, at_abs()),
            0x56 => modify!(lsr, at_dp_x()),
            0x5E => modify!(lsr, at_abs_x::<X8, true>()),
            0x66 => modify!(ror, at_dp()),
            0x6E => modify!(ror, at_abs()),
            0x76 => modify!(ror, at_dp_x()),
            0x7E => modify!(ror, at_abs_x::<X8, true>()),
            0xC6 => modify!(dec, at_dp()),
            0xCE => modify!(dec, at_abs()),
            0xD6 => modify!(dec, at_dp_x()),
            0xDE => modify!(dec, at_abs_x::<X8, true>()),
            0xE6 => modify!(inc, at_dp()),
            0xEE => modify!(inc, at_abs()),
            0xF6 => modify!(inc, at_dp_x()),
            0xFE => modify!(inc, at_abs_x::<X8, true>()),
            0x0A => self.modify_a::<M8>(Self::asl::<M8>),
            0x2A => self.modify_a::<M8>(Self::rol::<M8>),
            0x4A => self.modify_a::<M8>(Self::lsr::<M8>),
            0x6A => self.modify_a::<M8>(Self::ror::<M8>),
            0x1A => self.modify_a::<M8>(Self::inc::<M8>),
            0x3A => self.modify_a::<M8>(Self::dec::<M8>),
            0x04 => modify!(tsb, at_dp()),
            0x0C => modify!(tsb, at_abs()),
            0x14 => modify!(trb, at_dp()),
            0x1C => modify!(trb, at_abs()),
            0x24 => read!(bit, at_dp()),
            0x2C => read!(bit, at_abs()),
            0x34 => read!(bit, at_dp_x()),
            0x3C => read!(bit, at_abs_x::<X8, false>()),
            0x89 => {
                let value = self.immediate::<M8>();
                self.cpu.zero = self.cpu.a & value & if M8 { 0xFF } else { 0xFFFF } == 0;
            }
            0x64 => store!(0, at_dp()),
            0x74 => store!(0, at_dp_x()),
            0x9C => store!(0, at_abs()),
            0x9E => store!(0, at_abs_x::<X8, true>()),

            0xA2 => {
                let value = self.immediate::<X8>();
                self.cpu.x = self.index::<X8>(value);
            }
            0xA6 => load_index!(x, at_dp()),
            0xAE => load_index!(x, at_abs()),
            0xB6 => load_index!(x, at_dp_y()),
            0xBE => load_index!(x, at_abs_y::<X8, false>()),
            0xA0 => {
                let value = self.immediate::<X8>();
                self.cpu.y = self.index::<X8>(value);
            }
            0xA4 => load_index!(y, at_dp()),
            0xAC => load_index!(y, at_abs()),
            0xB4 => load_index!(y, at_dp_x()),
            0xBC => load_index!(y, at_abs_x::<X8, false>()),
            0x86 => store_index!(x, at_dp()),
            0x8E => store_index!(x, at_abs()),
            0x96 => store_index!(x, at_dp_y()),
            0x84 => store_index!(y, at_dp()),
            0x8C => store_index!(y, at_abs()),
            0x94 => store_index!(y, at_dp_x()),
            0xE0 => {
                let value = self.immediate::<X8>();
                self.compare::<X8>(self.cpu.x, value);
            }
            0xE4 => compare_index!(x, at_dp()),
            0xEC => compare_index!(x, at_abs()),
            0xC0 => {
                let value = self.immediate::<X8>();
                self.compare::<X8>(self.cpu.y, value);
            }
            0xC4 => compare_index!(y, at_dp()),
            0xCC => compare_index!(y, at_abs()),
            0xE8 => implied!(self.cpu.x = self.index::<X8>(self.cpu.x.wrapping_add(1))),
            0xCA => implied!(self.cpu.x = self.index::<X8>(self.cpu.x.wrapping_sub(1))),
            0xC8 => implied!(self.cpu.y = self.index::<X8>(self.cpu.y.wrapping_add(1))),
            0x88 => implied!(self.cpu.y = self.index::<X8>(self.cpu.y.wrapping_sub(1))),
            0xAA => implied!(self.cpu.x = self.index::<X8>(self.cpu.a)),
            0xA8 => implied!(self.cpu.y = self.index::<X8>(self.cpu.a)),
            0x9B => implied!(self.cpu.y = self.index::<X8>(self.cpu.x)),
            0xBB => implied!(self.cpu.x = self.index::<X8>(self.cpu.y)),
            0xBA => implied!(self.cpu.x = self.index::<X8>(self.cpu.s)),
            0x8A => implied!(self.set_a::<M8>(self.cpu.x)),
            0x98 => implied!(self.set_a::<M8>(self.cpu.y)),

            0x10 => self.branch(!self.cpu.negative),
            0x30 => self.branch(self.cpu.negative),
            0x50 => self.branch(!self.cpu.overflow),
            0x70 => self.branch(self.cpu.overflow),
            0x80 => self.branch(true),
            0x90 => self.branch(!self.cpu.carry),
            0xB0 => self.branch(self.cpu.carry),
            0xD0 => self.branch(!self.cpu.zero),
            0xF0 => self.branch(self.cpu.zero),
            0x18 => implied!(self.cpu.carry = false),
            0x38 => implied!(self.cpu.carry = true),
            0xD8 => implied!(self.cpu.decimal = false),
            0xF8 => implied!(self.cpu.decimal = true),
            0xB8 => implied!(self.cpu.overflow = false),
            0x48 => {
                self.clock += B::INTERNAL;
                if M8 {
                    self.push8(self.cpu.a as u8);
                } else {
                    self.push16(self.cpu.a);
                }
            }
            0x68 => {
                self.clock += 2 * B::INTERNAL;
                let value = if M8 {
                    u16::from(self.pull8())
                } else {
                    self.pull16()
                };
                self.set_a::<M8>(value);
            }
            0xDA => self.push_index::<X8>(self.cpu.x),
            0x5A => self.push_index::<X8>(self.cpu.y),
            0xFA => self.cpu.x = self.pull_index::<X8>(),
            0x7A => self.cpu.y = self.pull_index::<X8>(),
            0xEA => self.clock += B::INTERNAL,
            0x42 => {
                self.fetch8();
            }
            _ => self.execute_control(opcode),
        }
    }

    #[inline(always)]
    fn push_index<const X8: bool>(&mut self, value: u16) {
        self.clock += B::INTERNAL;
        if X8 {
            self.push8(value as u8);
        } else {
            self.push16(value);
        }
    }

    #[inline(always)]
    fn pull_index<const X8: bool>(&mut self) -> u16 {
        self.clock += 2 * B::INTERNAL;
        let value = if X8 {
            u16::from(self.pull8())
        } else {
            self.pull16()
        };
        self.index::<X8>(value)
    }

    #[inline(always)]
    fn branch(&mut self, taken: bool) {
        let offset = self.fetch8() as i8;
        if taken {
            self.clock += B::INTERNAL;
            self.cpu.pc = self.cpu.pc.wrapping_add_signed(i16::from(offset));
            if offset < 0 {
                self.skip_idle_loop();
            }
        }
    }
}
