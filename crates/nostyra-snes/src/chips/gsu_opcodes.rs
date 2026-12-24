//! The GSU instruction set.

use crate::chips::gsu::{Gsu, Memory, OWNS_RAM, OWNS_ROM};

impl Gsu {
    /// Executes instructions up to `until`; with `HOLD`, a STOP is left for later.
    pub(super) fn run<const HOLD: bool>(&mut self, memory: &mut Memory, until: i32) {
        const BOTH: u8 = OWNS_ROM | OWNS_RAM;
        let owns_both = self.screen_mode & BOTH == BOTH;
        while self.running && self.clock < until {
            if owns_both {
                self.try_steps(memory, until);
                if self.clock >= until {
                    return;
                }
            }
            // The rest goes one instruction at a time.
            if !owns_both && self.must_wait() {
                // The main CPU holds the memory this instruction needs.
                self.clock = until;
                return;
            }
            if HOLD && self.pipeline == 0 {
                return;
            }
            self.interpret(memory);
        }
    }

    /// Executes the instruction in the pipeline, prefix or not.
    #[inline(always)]
    pub(super) fn interpret(&mut self, memory: &mut Memory) {
        let opcode = self.pipeline;
        self.r[15] = self.next_pc;
        self.next_pc = self.next_pc.wrapping_add(1);
        self.fetch(memory);
        self.execute(memory, opcode);
    }

    /// Whether the next instruction touches a memory the main CPU has not handed over.
    fn must_wait(&self) -> bool {
        let at = self.next_pc.wrapping_sub(self.cache_base);
        let cached = at < 512 && self.cache_valid >> (at >> 4) & 1 != 0;
        let code_in_rom = self.program_bank < 0x60;
        let (mut rom, mut ram) = (!cached && code_in_rom, !cached && !code_in_rom);
        match self.pipeline {
            0x30..=0x3B | 0x40..=0x4C | 0x90 => ram = true,
            0xA0..=0xAF | 0xF0..=0xFF => ram |= self.alt != 0,
            0xDF | 0xEF => rom = true,
            _ => {}
        }
        rom && self.screen_mode & OWNS_ROM == 0 || ram && self.screen_mode & OWNS_RAM == 0
    }

    #[inline(always)]
    fn sr(&self) -> u16 {
        self.r[usize::from(self.source & 15)]
    }

    #[inline(always)]
    fn set(&mut self, memory: &Memory, register: u8, value: u16) {
        self.r[usize::from(register & 15)] = value;
        if register >= 14 {
            if register == 14 {
                self.load_rom_buffer(memory);
            } else {
                self.next_pc = value;
            }
        }
    }

    #[inline(always)]
    fn set_target(&mut self, memory: &Memory, value: u16) {
        self.set(memory, self.target, value);
    }

    #[inline(always)]
    fn set_result(&mut self, memory: &Memory, value: u16) {
        (self.zero, self.sign) = (value, value);
        self.set_target(memory, value);
    }

    /// Results whose sign is bit 7.
    #[inline(always)]
    fn set_byte_result(&mut self, memory: &Memory, value: u16) {
        (self.zero, self.sign) = (value, value << 8);
        self.set_target(memory, value);
    }

    /// Ends every instruction except prefixes and branches.
    #[inline(always)]
    fn end(&mut self) {
        (self.alt, self.with) = (0, false);
        (self.source, self.target) = (0, 0);
    }

    #[inline(always)]
    fn branch(&mut self, memory: &Memory, taken: bool) {
        let offset = self.operand(memory) as i8;
        if taken {
            self.next_pc = self.r[15].wrapping_add(offset as u16);
        }
    }

    /// Second operand: a register, or the opcode's low digit with ALT2.
    #[inline(always)]
    fn argument(&self, opcode: u8) -> u16 {
        if self.alt & 2 != 0 {
            u16::from(opcode & 15)
        } else {
            self.r[usize::from(opcode & 15)]
        }
    }

    #[inline(always)]
    pub(super) fn sum(&mut self, left: u16, value: u16, carry: bool) -> u16 {
        let sum = u32::from(left) + u32::from(value) + u32::from(carry);
        let result = sum as u16;
        self.carry = sum > 0xFFFF;
        self.overflow = !(left ^ value) & (left ^ result) & 0x8000 != 0;
        result
    }

    #[inline(always)]
    pub(super) fn difference(&mut self, left: u16, value: u16, borrow: bool) -> u16 {
        let difference = i32::from(left) - i32::from(value) - i32::from(borrow);
        let result = difference as u16;
        self.carry = difference >= 0;
        self.overflow = (left ^ value) & (left ^ result) & 0x8000 != 0;
        result
    }

    /// The flags report which high bits any of the two merged bytes uses.
    #[inline(always)]
    pub(super) fn set_merge_flags(&mut self, value: u16) {
        self.overflow = value & 0xC0C0 != 0;
        self.sign = u16::from(value & 0x8080 != 0) << 15;
        self.carry = value & 0xE0E0 != 0;
        self.zero = u16::from(value & 0xF0F0 == 0);
    }

    #[inline(always)]
    fn execute(&mut self, memory: &mut Memory, opcode: u8) {
        let n = opcode & 15;
        let register = usize::from(n);
        let negative = self.sign & 0x8000 != 0;
        match opcode {
            0x05 => return self.branch(memory, true),
            0x06 => return self.branch(memory, negative == self.overflow),
            0x07 => return self.branch(memory, negative != self.overflow),
            0x08 => return self.branch(memory, self.zero != 0),
            0x09 => return self.branch(memory, self.zero == 0),
            0x0A => return self.branch(memory, !negative),
            0x0B => return self.branch(memory, negative),
            0x0C => return self.branch(memory, !self.carry),
            0x0D => return self.branch(memory, self.carry),
            0x0E => return self.branch(memory, !self.overflow),
            0x0F => return self.branch(memory, self.overflow),
            0x10..=0x1F => {
                if !self.with {
                    self.target = n;
                    return;
                }
                self.set(memory, n, self.sr());
            }
            0x20..=0x2F => {
                (self.source, self.target, self.with) = (n, n, true);
                return;
            }
            0x3D..=0x3F => {
                self.with = false;
                self.alt |= n - 12;
                return;
            }
            0xB0..=0xBF => {
                if !self.with {
                    self.source = n;
                    return;
                }
                let value = self.r[register];
                self.overflow = value & 0x80 != 0;
                self.set_result(memory, value);
            }
            0x00 => self.stop(),
            0x01 => {}
            0x02 => {
                if self.cache_base != self.r[15] & 0xFFF0 {
                    self.set_cache_base(self.r[15]);
                }
            }
            0x03 => {
                let value = self.sr();
                self.carry = value & 1 != 0;
                self.set_result(memory, value >> 1);
            }
            0x04 => {
                let value = self.sr();
                let carry = std::mem::replace(&mut self.carry, value & 0x8000 != 0);
                self.set_result(memory, value << 1 | u16::from(carry));
            }
            0x30..=0x3B => {
                let (address, value) = (self.r[register], self.sr());
                self.ram_address = address;
                if self.alt & 1 != 0 {
                    self.store_byte(memory, address, value as u8);
                } else {
                    self.store_word(memory, address, value);
                }
            }
            0x3C => {
                self.r[12] = self.r[12].wrapping_sub(1);
                (self.zero, self.sign) = (self.r[12], self.r[12]);
                if self.zero != 0 {
                    self.next_pc = self.r[13];
                }
            }
            0x40..=0x4B => {
                let address = self.r[register];
                let value = if self.alt & 1 != 0 {
                    self.load_byte(memory, address)
                } else {
                    self.load_word(memory, address)
                };
                self.set_target(memory, value);
            }
            0x4C => {
                if self.alt & 1 == 0 {
                    self.plot(memory);
                } else {
                    let value = self.read_pixel(memory);
                    self.set_result(memory, value);
                }
            }
            0x4D => {
                let value = self.sr().swap_bytes();
                self.set_result(memory, value);
            }
            0x4E => {
                let value = self.sr() as u8;
                if self.alt & 1 == 0 {
                    self.set_color(value);
                } else {
                    self.plot_options = value & 0x1F;
                }
            }
            0x4F => {
                let value = !self.sr();
                self.set_result(memory, value);
            }
            0x50..=0x5F => {
                let carry = self.alt & 1 != 0 && self.carry;
                let value = self.sum(self.sr(), self.argument(opcode), carry);
                self.set_result(memory, value);
            }
            0x60..=0x6F => {
                let right = if self.alt == 3 {
                    self.r[register]
                } else {
                    self.argument(opcode)
                };
                let value = self.difference(self.sr(), right, self.alt == 1 && !self.carry);
                (self.zero, self.sign) = (value, value);
                if self.alt != 3 {
                    self.set_target(memory, value);
                }
            }
            0x70 => {
                let value = self.r[7] & 0xFF00 | self.r[8] >> 8;
                self.set_target(memory, value);
                self.set_merge_flags(value);
            }
            0x71..=0x7F => {
                let mask = self.argument(opcode);
                let mask = if self.alt & 1 != 0 { !mask } else { mask };
                let value = self.sr() & mask;
                self.set_result(memory, value);
            }
            0x80..=0x8F => {
                let (left, right) = (self.sr(), self.argument(opcode));
                let value = if self.alt & 1 != 0 {
                    (left & 0xFF) * (right & 0xFF)
                } else {
                    (i16::from(left as i8) * i16::from(right as i8)) as u16
                };
                self.clock += self.short_multiply;
                self.set_result(memory, value);
            }
            0x90 => {
                let value = self.sr();
                self.store_word(memory, self.ram_address, value);
            }
            0x91..=0x94 => self.r[11] = self.r[15].wrapping_add(u16::from(n)),
            0x95 => {
                let value = self.sr() as i8 as u16;
                self.set_result(memory, value);
            }
            0x96 => {
                let value = self.sr();
                self.carry = value & 1 != 0;
                // DIV2 rounds -1 up to 0.
                let minus_one = self.alt & 1 != 0 && value == 0xFFFF;
                let half = if minus_one {
                    0
                } else {
                    (value as i16 >> 1) as u16
                };
                self.set_result(memory, half);
            }
            0x97 => {
                let value = self.sr();
                let carry = std::mem::replace(&mut self.carry, value & 1 != 0);
                self.set_result(memory, value >> 1 | u16::from(carry) << 15);
            }
            0x98..=0x9D => {
                let address = self.r[register];
                if self.alt & 1 == 0 {
                    self.next_pc = address;
                } else {
                    self.program_bank = address as u8 & 0x7F;
                    self.next_pc = self.sr();
                    self.set_cache_base(self.next_pc);
                }
            }
            0x9E => {
                let value = self.sr() & 0xFF;
                self.set_byte_result(memory, value);
            }
            0x9F => {
                let product = i32::from(self.sr() as i16) * i32::from(self.r[6] as i16);
                self.clock += self.long_multiply;
                if self.alt & 1 != 0 {
                    self.r[4] = product as u16;
                }
                self.carry = product & 0x8000 != 0;
                self.set_result(memory, (product >> 16) as u16);
            }
            0xA0..=0xAF => {
                let byte = self.operand(memory);
                match self.alt {
                    0 => self.set(memory, n, byte as i8 as u16),
                    2 => self.store_register(memory, u16::from(byte) << 1, n),
                    _ => {
                        let value = self.load_word(memory, u16::from(byte) << 1);
                        self.set(memory, n, value);
                    }
                }
            }
            0xC0 => {
                let value = self.sr() >> 8;
                self.set_byte_result(memory, value);
            }
            0xC1..=0xCF => {
                let right = self.argument(opcode);
                let left = self.sr();
                let value = if self.alt & 1 != 0 {
                    left ^ right
                } else {
                    left | right
                };
                self.set_result(memory, value);
            }
            0xD0..=0xDE => {
                let value = self.r[register].wrapping_add(1);
                (self.zero, self.sign) = (value, value);
                self.set(memory, n, value);
            }
            0xE0..=0xEE => {
                let value = self.r[register].wrapping_sub(1);
                (self.zero, self.sign) = (value, value);
                self.set(memory, n, value);
            }
            0xDF => match self.alt {
                2 => {
                    self.wait_for_ram();
                    self.ram_bank = self.sr() as u8 & 1;
                }
                3 => {
                    self.wait_for_rom();
                    self.rom_bank = self.sr() as u8 & 0x7F;
                }
                _ => {
                    self.wait_for_rom();
                    self.set_color(self.rom_buffer);
                }
            },
            0xEF => {
                self.wait_for_rom();
                let byte = u16::from(self.rom_buffer);
                let value = match self.alt {
                    0 => byte,
                    1 => byte << 8 | self.sr() & 0xFF,
                    2 => self.sr() & 0xFF00 | byte,
                    _ => byte as u8 as i8 as u16,
                };
                self.set_target(memory, value);
            }
            0xF0..=0xFF => {
                let low = self.operand(memory);
                let word = u16::from_le_bytes([low, self.operand(memory)]);
                match self.alt {
                    0 => self.set(memory, n, word),
                    2 => self.store_register(memory, word, n),
                    _ => {
                        let value = self.load_word(memory, word);
                        self.set(memory, n, value);
                    }
                }
            }
        }
        self.end();
    }

    fn store_register(&mut self, memory: &mut Memory, address: u16, register: u8) {
        self.ram_address = address;
        self.store_word(memory, address, self.r[usize::from(register & 15)]);
    }
}
