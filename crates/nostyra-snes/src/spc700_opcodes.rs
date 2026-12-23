//! SPC700 instruction decoder.

use crate::apu::Apu;
use crate::apu_boot::{BootLoader, BOOT_ENTRY};
use crate::spc700::{ADC, AND, CMP, EOR, OR, SBC};

/// Cycles per opcode; a taken branch adds two.
#[rustfmt::skip]
const CYCLES: [u8; 256] = [
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 6, 8,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 4, 6,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 5, 2,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 3, 8,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 6, 6,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 4, 5, 2, 2, 4, 3,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 5, 5,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 6,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 2, 4, 5,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 12, 5,
    3, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 2, 4, 4,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 4,
    3, 8, 4, 5, 4, 5, 4, 7, 2, 5, 6, 4, 5, 2, 4, 9,
    2, 8, 4, 5, 5, 6, 6, 7, 4, 5, 5, 5, 2, 2, 6, 3,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 4, 5, 3, 4, 3, 4, 3,
    2, 8, 4, 5, 4, 5, 5, 6, 3, 4, 5, 4, 2, 2, 4, 3,
];

impl Apu {
    /// Runs the instructions that reach the ports by the target cycle, or until the boot
    /// program is entered; returns whether it was.
    ///
    /// Both directions matter to a cycle or two. Star Ocean's sound program confirms three
    /// bytes before it reads them, and the CPU sends the next three as soon as it sees that.
    pub(crate) fn run_smp(&mut self) -> bool {
        while self.cycles < self.target {
            if self.smp.pc >= BOOT_ENTRY && self.boot_rom_mapped {
                self.boot = BootLoader::start();
                return true;
            }
            let opcode = self.ram[usize::from(self.smp.pc)];
            let end = self.cycles + u64::from(CYCLES[usize::from(opcode)]);
            if end > self.target && self.cycles + self.port_cycle(opcode) > self.target {
                break;
            }
            self.cycles = end;
            self.smp.pc = self.smp.pc.wrapping_add(1);
            self.execute(opcode);
        }
        false
    }

    /// The cycle of the coming instruction that can touch a CPU port. It is the last one,
    /// except where work follows a read.
    #[cold]
    fn port_cycle(&self, opcode: u8) -> u64 {
        let last = CYCLES[usize::from(opcode)];
        let cycle = match opcode {
            // MOV dp,dp and the arithmetic between two direct-page bytes read their source
            // first, but write in the last cycle.
            0xFA | 0x09 | 0x29 | 0x49 | 0x69 | 0x89 | 0xA9 => {
                let target = self.ram[usize::from(self.smp.pc.wrapping_add(2))];
                if (0xF4..=0xF7).contains(&target) {
                    last
                } else {
                    3
                }
            }
            // CMP dp,#imm.
            0x78 => 4,
            // CBNE and the sixteen BBS and BBC branch after the read.
            0x2E => 3,
            0xDE => 4,
            _ if opcode & 0xF == 3 => 3,
            _ => last,
        };
        u64::from(cycle)
    }

    #[inline(always)]
    fn execute(&mut self, opcode: u8) {
        macro_rules! alu_a {
            ($op:ident, $address:expr) => {{
                let address = $address;
                let value = self.read(address);
                self.smp.a = self.alu::<$op>(self.smp.a, value);
            }};
        }
        macro_rules! modify {
            ($op:ident, $address:expr) => {{
                let address = $address;
                let value = self.read(address);
                let result = self.$op(value);
                self.write(address, result);
            }};
        }
        macro_rules! load {
            ($register:ident, $address:expr) => {{
                let address = $address;
                let value = self.read(address);
                self.smp.$register = self.smp.nz(value);
            }};
        }
        macro_rules! store {
            ($register:ident, $address:expr) => {{
                let address = $address;
                self.write(address, self.smp.$register);
            }};
        }
        macro_rules! compare {
            ($register:ident, $address:expr) => {{
                let address = $address;
                let value = self.read(address);
                self.alu::<CMP>(self.smp.$register, value);
            }};
        }
        match opcode {
            0x04 => alu_a!(OR, self.fetch_dp()),
            0x05 => alu_a!(OR, self.fetch_word()),
            0x06 => alu_a!(OR, self.dp(self.smp.x)),
            0x07 => alu_a!(OR, self.at_indexed_indirect()),
            0x14 => alu_a!(OR, self.fetch_dp_indexed(self.smp.x)),
            0x15 => alu_a!(OR, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0x16 => alu_a!(OR, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0x17 => alu_a!(OR, self.at_indirect_indexed()),
            0x08 => {
                let value = self.fetch();
                self.smp.a = self.alu::<OR>(self.smp.a, value);
            }
            0x09 => self.alu_dp_dp::<OR>(),
            0x18 => self.alu_dp_immediate::<OR>(),
            0x19 => self.alu_x_y::<OR>(),
            0x24 => alu_a!(AND, self.fetch_dp()),
            0x25 => alu_a!(AND, self.fetch_word()),
            0x26 => alu_a!(AND, self.dp(self.smp.x)),
            0x27 => alu_a!(AND, self.at_indexed_indirect()),
            0x34 => alu_a!(AND, self.fetch_dp_indexed(self.smp.x)),
            0x35 => alu_a!(AND, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0x36 => alu_a!(AND, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0x37 => alu_a!(AND, self.at_indirect_indexed()),
            0x28 => {
                let value = self.fetch();
                self.smp.a = self.alu::<AND>(self.smp.a, value);
            }
            0x29 => self.alu_dp_dp::<AND>(),
            0x38 => self.alu_dp_immediate::<AND>(),
            0x39 => self.alu_x_y::<AND>(),
            0x44 => alu_a!(EOR, self.fetch_dp()),
            0x45 => alu_a!(EOR, self.fetch_word()),
            0x46 => alu_a!(EOR, self.dp(self.smp.x)),
            0x47 => alu_a!(EOR, self.at_indexed_indirect()),
            0x54 => alu_a!(EOR, self.fetch_dp_indexed(self.smp.x)),
            0x55 => alu_a!(EOR, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0x56 => alu_a!(EOR, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0x57 => alu_a!(EOR, self.at_indirect_indexed()),
            0x48 => {
                let value = self.fetch();
                self.smp.a = self.alu::<EOR>(self.smp.a, value);
            }
            0x49 => self.alu_dp_dp::<EOR>(),
            0x58 => self.alu_dp_immediate::<EOR>(),
            0x59 => self.alu_x_y::<EOR>(),
            0x64 => alu_a!(CMP, self.fetch_dp()),
            0x65 => alu_a!(CMP, self.fetch_word()),
            0x66 => alu_a!(CMP, self.dp(self.smp.x)),
            0x67 => alu_a!(CMP, self.at_indexed_indirect()),
            0x74 => alu_a!(CMP, self.fetch_dp_indexed(self.smp.x)),
            0x75 => alu_a!(CMP, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0x76 => alu_a!(CMP, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0x77 => alu_a!(CMP, self.at_indirect_indexed()),
            0x68 => {
                let value = self.fetch();
                self.smp.a = self.alu::<CMP>(self.smp.a, value);
            }
            0x69 => self.alu_dp_dp::<CMP>(),
            0x78 => self.alu_dp_immediate::<CMP>(),
            0x79 => self.alu_x_y::<CMP>(),
            0x84 => alu_a!(ADC, self.fetch_dp()),
            0x85 => alu_a!(ADC, self.fetch_word()),
            0x86 => alu_a!(ADC, self.dp(self.smp.x)),
            0x87 => alu_a!(ADC, self.at_indexed_indirect()),
            0x94 => alu_a!(ADC, self.fetch_dp_indexed(self.smp.x)),
            0x95 => alu_a!(ADC, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0x96 => alu_a!(ADC, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0x97 => alu_a!(ADC, self.at_indirect_indexed()),
            0x88 => {
                let value = self.fetch();
                self.smp.a = self.alu::<ADC>(self.smp.a, value);
            }
            0x89 => self.alu_dp_dp::<ADC>(),
            0x98 => self.alu_dp_immediate::<ADC>(),
            0x99 => self.alu_x_y::<ADC>(),
            0xA4 => alu_a!(SBC, self.fetch_dp()),
            0xA5 => alu_a!(SBC, self.fetch_word()),
            0xA6 => alu_a!(SBC, self.dp(self.smp.x)),
            0xA7 => alu_a!(SBC, self.at_indexed_indirect()),
            0xB4 => alu_a!(SBC, self.fetch_dp_indexed(self.smp.x)),
            0xB5 => alu_a!(SBC, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0xB6 => alu_a!(SBC, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0xB7 => alu_a!(SBC, self.at_indirect_indexed()),
            0xA8 => {
                let value = self.fetch();
                self.smp.a = self.alu::<SBC>(self.smp.a, value);
            }
            0xA9 => self.alu_dp_dp::<SBC>(),
            0xB8 => self.alu_dp_immediate::<SBC>(),
            0xB9 => self.alu_x_y::<SBC>(),

            0x0B => modify!(asl, self.fetch_dp()),
            0x0C => modify!(asl, self.fetch_word()),
            0x1B => modify!(asl, self.fetch_dp_indexed(self.smp.x)),
            0x1C => self.smp.a = self.asl(self.smp.a),
            0x2B => modify!(rol, self.fetch_dp()),
            0x2C => modify!(rol, self.fetch_word()),
            0x3B => modify!(rol, self.fetch_dp_indexed(self.smp.x)),
            0x3C => self.smp.a = self.rol(self.smp.a),
            0x4B => modify!(lsr, self.fetch_dp()),
            0x4C => modify!(lsr, self.fetch_word()),
            0x5B => modify!(lsr, self.fetch_dp_indexed(self.smp.x)),
            0x5C => self.smp.a = self.lsr(self.smp.a),
            0x6B => modify!(ror, self.fetch_dp()),
            0x6C => modify!(ror, self.fetch_word()),
            0x7B => modify!(ror, self.fetch_dp_indexed(self.smp.x)),
            0x7C => self.smp.a = self.ror(self.smp.a),
            0x8B => modify!(dec, self.fetch_dp()),
            0x8C => modify!(dec, self.fetch_word()),
            0x9B => modify!(dec, self.fetch_dp_indexed(self.smp.x)),
            0x9C => self.smp.a = self.dec(self.smp.a),
            0xAB => modify!(inc, self.fetch_dp()),
            0xAC => modify!(inc, self.fetch_word()),
            0xBB => modify!(inc, self.fetch_dp_indexed(self.smp.x)),
            0xBC => self.smp.a = self.inc(self.smp.a),
            0x1D => self.smp.x = self.dec(self.smp.x),
            0x3D => self.smp.x = self.inc(self.smp.x),
            0xDC => self.smp.y = self.dec(self.smp.y),
            0xFC => self.smp.y = self.inc(self.smp.y),

            0xE8 => {
                let value = self.fetch();
                self.smp.a = self.smp.nz(value);
            }
            0xCD => {
                let value = self.fetch();
                self.smp.x = self.smp.nz(value);
            }
            0x8D => {
                let value = self.fetch();
                self.smp.y = self.smp.nz(value);
            }
            0xE4 => load!(a, self.fetch_dp()),
            0xE5 => load!(a, self.fetch_word()),
            0xE6 => load!(a, self.dp(self.smp.x)),
            0xE7 => load!(a, self.at_indexed_indirect()),
            0xF4 => load!(a, self.fetch_dp_indexed(self.smp.x)),
            0xF5 => load!(a, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0xF6 => load!(a, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0xF7 => load!(a, self.at_indirect_indexed()),
            0xBF => {
                load!(a, self.dp(self.smp.x));
                self.smp.x = self.smp.x.wrapping_add(1);
            }
            0xE9 => load!(x, self.fetch_word()),
            0xF8 => load!(x, self.fetch_dp()),
            0xF9 => load!(x, self.fetch_dp_indexed(self.smp.y)),
            0xEB => load!(y, self.fetch_dp()),
            0xEC => load!(y, self.fetch_word()),
            0xFB => load!(y, self.fetch_dp_indexed(self.smp.x)),
            0xC4 => store!(a, self.fetch_dp()),
            0xC5 => store!(a, self.fetch_word()),
            0xC6 => store!(a, self.dp(self.smp.x)),
            0xC7 => store!(a, self.at_indexed_indirect()),
            0xD4 => store!(a, self.fetch_dp_indexed(self.smp.x)),
            0xD5 => store!(a, self.fetch_word().wrapping_add(u16::from(self.smp.x))),
            0xD6 => store!(a, self.fetch_word().wrapping_add(u16::from(self.smp.y))),
            0xD7 => store!(a, self.at_indirect_indexed()),
            0xAF => {
                store!(a, self.dp(self.smp.x));
                self.smp.x = self.smp.x.wrapping_add(1);
            }
            0xC9 => store!(x, self.fetch_word()),
            0xD8 => store!(x, self.fetch_dp()),
            0xD9 => store!(x, self.fetch_dp_indexed(self.smp.y)),
            0xCB => store!(y, self.fetch_dp()),
            0xCC => store!(y, self.fetch_word()),
            0xDB => store!(y, self.fetch_dp_indexed(self.smp.x)),
            0xFA => {
                let source = self.fetch_dp();
                let value = self.read(source);
                let target = self.fetch_dp();
                self.write(target, value);
            }
            0x8F => {
                let value = self.fetch();
                let target = self.fetch_dp();
                self.write(target, value);
            }
            0x7D => self.smp.a = self.smp.nz(self.smp.x),
            0xDD => self.smp.a = self.smp.nz(self.smp.y),
            0x5D => self.smp.x = self.smp.nz(self.smp.a),
            0xFD => self.smp.y = self.smp.nz(self.smp.a),
            0x9D => self.smp.x = self.smp.nz(self.smp.sp),
            0xBD => self.smp.sp = self.smp.x,

            0xC8 => {
                let value = self.fetch();
                self.alu::<CMP>(self.smp.x, value);
            }
            0xAD => {
                let value = self.fetch();
                self.alu::<CMP>(self.smp.y, value);
            }
            0x3E => compare!(x, self.fetch_dp()),
            0x1E => compare!(x, self.fetch_word()),
            0x7E => compare!(y, self.fetch_dp()),
            0x5E => compare!(y, self.fetch_word()),

            0x10 => self.branch(!self.smp.negative),
            0x30 => self.branch(self.smp.negative),
            0x50 => self.branch(!self.smp.overflow),
            0x70 => self.branch(self.smp.overflow),
            0x90 => self.branch(!self.smp.carry),
            0xB0 => self.branch(self.smp.carry),
            0xD0 => self.branch(!self.smp.zero),
            0xF0 => self.branch(self.smp.zero),
            0x2F => self.branch(true),
            _ => self.execute_other(opcode),
        }
    }

    #[inline(always)]
    fn at_indexed_indirect(&mut self) -> u16 {
        let pointer = self.fetch_dp_indexed(self.smp.x);
        self.read_dp_word(pointer)
    }

    #[inline(always)]
    fn at_indirect_indexed(&mut self) -> u16 {
        let pointer = self.fetch_dp();
        self.read_dp_word(pointer)
            .wrapping_add(u16::from(self.smp.y))
    }

    /// Stores an ALU result, except that CMP leaves memory alone.
    #[inline(always)]
    fn alu_memory<const OP: u8>(&mut self, address: u16, operand: u8) {
        let value = self.read(address);
        let result = self.alu::<OP>(value, operand);
        if OP != CMP {
            self.write(address, result);
        }
    }

    fn alu_dp_dp<const OP: u8>(&mut self) {
        let source = self.fetch_dp();
        let operand = self.read(source);
        let target = self.fetch_dp();
        self.alu_memory::<OP>(target, operand);
    }

    fn alu_dp_immediate<const OP: u8>(&mut self) {
        let operand = self.fetch();
        let target = self.fetch_dp();
        self.alu_memory::<OP>(target, operand);
    }

    fn alu_x_y<const OP: u8>(&mut self) {
        let operand = self.read(self.dp(self.smp.y));
        self.alu_memory::<OP>(self.dp(self.smp.x), operand);
    }

    #[inline(always)]
    fn asl(&mut self, value: u8) -> u8 {
        self.smp.carry = value & 0x80 != 0;
        self.smp.nz(value << 1)
    }

    #[inline(always)]
    fn lsr(&mut self, value: u8) -> u8 {
        self.smp.carry = value & 1 != 0;
        self.smp.nz(value >> 1)
    }

    #[inline(always)]
    fn rol(&mut self, value: u8) -> u8 {
        let carry = u8::from(self.smp.carry);
        self.smp.carry = value & 0x80 != 0;
        self.smp.nz(value << 1 | carry)
    }

    #[inline(always)]
    fn ror(&mut self, value: u8) -> u8 {
        let carry = u8::from(self.smp.carry) << 7;
        self.smp.carry = value & 1 != 0;
        self.smp.nz(value >> 1 | carry)
    }

    #[inline(always)]
    fn inc(&mut self, value: u8) -> u8 {
        self.smp.nz(value.wrapping_add(1))
    }

    #[inline(always)]
    fn dec(&mut self, value: u8) -> u8 {
        self.smp.nz(value.wrapping_sub(1))
    }

    #[inline(always)]
    pub(crate) fn branch(&mut self, taken: bool) {
        let offset = self.fetch() as i8;
        if taken {
            self.cycles += 2;
            self.smp.pc = self.smp.pc.wrapping_add_signed(i16::from(offset));
            if offset < 0 {
                self.skip_idle_loop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apu_with(program: &[u8]) -> Apu {
        let mut apu = Apu::new();
        apu.boot_rom_mapped = false;
        apu.ram[0x200..0x200 + program.len()].copy_from_slice(program);
        apu.smp.pc = 0x200;
        apu
    }

    #[test]
    fn a_port_write_shows_when_the_instruction_ends() {
        // MOV $F4,$10: five cycles, the last one writes.
        let mut apu = apu_with(&[0xFA, 0x10, 0xF4]);
        apu.ram[0x10] = 0x55;
        apu.target = 4;
        apu.run_smp();
        assert_eq!(apu.read_port(0), 0);
        apu.target = 5;
        apu.run_smp();
        assert_eq!(apu.read_port(0), 0x55);
    }

    #[test]
    fn a_port_read_happens_before_the_instruction_ends() {
        // MOV $10,$F7: five cycles, the third one reads.
        let mut apu = apu_with(&[0xFA, 0xF7, 0x10]);
        apu.write_port(3, 1);
        apu.target = 3;
        apu.run_smp();
        apu.write_port(3, 2);
        apu.target = 5;
        apu.run_smp();
        assert_eq!(apu.ram[0x10], 1);
    }
}
