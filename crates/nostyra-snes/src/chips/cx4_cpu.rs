//! The CX4's processor, a Hitachi HG51B169: 24-bit accumulator machine with 16-bit
//! instructions that it runs from a two-page program cache.

use super::cx4_tables;
use crate::memory_map::MemoryMap;
use crate::state_codec::{state_fields, StateCodec, StateItem};

const MASK: u32 = 0xFF_FFFF;
const SIGN: u32 = 0x80_0000;
pub const RAM: usize = 0xC00;
/// Instructions per cache page.
const PAGE: usize = 256;
/// The constants behind register numbers $50-$5F.
const CONSTANTS: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x00FF00, 0xFF0000, 0x00FFFF, 0xFFFF00, 0x800000, 0x7FFFFF, 0x008000,
    0x007FFF, 0xFF7FFF, 0xFFFF7F, 0x010000, 0xFEFFFF, 0x000100, 0x00FEFF,
];

pub struct Cpu {
    pub running: bool,
    pub registers: [u32; 16],
    pub pc: u8,
    /// The page the next far jump goes to, and the one that is running.
    pub page: u16,
    pub current_page: u16,
    pub program_base: u32,
    /// Extra clocks of a cartridge access.
    pub rom_wait: u8,
    pub ram_wait: u8,
    a: u32,
    product: u64,
    bus_address: u32,
    bus_data: u32,
    rom_data: u32,
    ram_data: u32,
    ram_address: u16,
    zero: bool,
    negative: bool,
    carry: bool,
    overflow: bool,
    stack: [u32; 8],
    /// Clocks owed (negative) or available for the current slice.
    pub budget: i32,
    /// Address of each cached page plus one; 0 is empty.
    cached: [u32; 2],
    newest: u8,
    active: u8,
    code: [[u16; PAGE]; 2],
    pub ram: [u8; RAM],
    tables: [u32; 1024],
}

state_fields!(Cpu: running, registers, pc, page, current_page, program_base, rom_wait, ram_wait,
    a, product, bus_address, bus_data, rom_data, ram_data, ram_address, zero, negative, carry,
    overflow, stack, budget, cached, newest, active, code, ram);

impl Cpu {
    pub fn new() -> Self {
        Self {
            running: false,
            registers: [0; 16],
            pc: 0,
            page: 0,
            current_page: 0,
            program_base: 0,
            rom_wait: 3,
            ram_wait: 3,
            a: 0,
            product: 0,
            bus_address: 0,
            bus_data: 0,
            rom_data: 0,
            ram_data: 0,
            ram_address: 0,
            zero: false,
            negative: false,
            carry: false,
            overflow: false,
            stack: [0; 8],
            budget: 0,
            cached: [0; 2],
            newest: 0,
            active: 0,
            code: [[0; PAGE]; 2],
            ram: [0; RAM],
            tables: cx4_tables::data_rom(),
        }
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        self.sync(codec);
        // Indexes from a damaged file must stay inside their arrays.
        self.active &= 1;
        self.newest &= 1;
    }

    pub fn start(&mut self, page: u16, pc: u8, map: &MemoryMap) {
        self.page = page & 0x7FFF;
        self.pc = pc;
        self.running = true;
        self.enter_page(map);
    }

    pub fn run(&mut self, map: &MemoryMap) {
        while self.running && self.budget > 0 {
            let opcode = self.code[usize::from(self.active)][usize::from(self.pc)];
            self.pc = self.pc.wrapping_add(1);
            if self.pc == 0 {
                // Running off the end of a page goes on in the page of the next far jump.
                self.enter_page(map);
            }
            self.budget -= 1;
            self.execute(opcode, map);
        }
    }

    /// Makes `page` the running one, loading it into the older cache page if necessary.
    fn enter_page(&mut self, map: &MemoryMap) {
        self.current_page = self.page;
        self.active = self.load_page(self.page, map);
    }

    pub fn load_page(&mut self, page: u16, map: &MemoryMap) -> u8 {
        let start = self.program_base.wrapping_add(u32::from(page) * 512) & MASK;
        if let Some(found) = self.cached.iter().position(|&tag| tag == start + 1) {
            return found as u8;
        }
        let slot = self.newest ^ 1;
        for (i, word) in self.code[usize::from(slot)].iter_mut().enumerate() {
            let at = start + i as u32 * 2;
            *word = u16::from_le_bytes([map.peek(at & MASK), map.peek((at + 1) & MASK)]);
        }
        self.cached[usize::from(slot)] = start + 1;
        self.newest = slot;
        self.budget -= PAGE as i32 * 2 * (1 + i32::from(self.rom_wait));
        slot
    }

    fn execute(&mut self, opcode: u16, map: &MemoryMap) {
        let low = opcode as u8;
        // Bit 10 chooses between a register and a small number.
        let operand = |cpu: &mut Self| match opcode & 0x0400 {
            0 => cpu.read_register(low, map),
            _ => u32::from(low),
        };
        match opcode >> 10 {
            0x02 => self.jump(true, opcode, map),
            0x03 => self.jump(self.zero, opcode, map),
            0x04 => self.jump(self.carry, opcode, map),
            0x05 => self.jump(self.negative, opcode, map),
            0x06 => self.jump(self.overflow, opcode, map),
            // $24-$27: skip the next instruction if a flag has the given value.
            0x09 => {
                let flag = match opcode >> 8 & 3 {
                    0 => self.overflow,
                    1 => self.carry,
                    2 => self.zero,
                    _ => self.negative,
                };
                if flag == (low & 1 != 0) {
                    self.pc = self.pc.wrapping_add(1);
                    self.budget -= 1;
                    if self.pc == 0 {
                        self.enter_page(map);
                    }
                }
            }
            0x0A => self.call(true, opcode, map),
            0x0B => self.call(self.zero, opcode, map),
            0x0C => self.call(self.carry, opcode, map),
            0x0D => self.call(self.negative, opcode, map),
            0x0E => self.call(self.overflow, opcode, map),
            0x0F => self.return_from_call(map),
            0x10 => self.bus_address = self.bus_address.wrapping_add(1) & MASK,
            0x12 | 0x13 => {
                let value = operand(self);
                self.subtract(value, self.shifted(opcode));
            }
            0x14 | 0x15 => {
                let value = operand(self);
                self.subtract(self.shifted(opcode), value);
            }
            0x16 => {
                self.a = match opcode >> 8 & 3 {
                    1 => i32::from(self.a as i8) as u32 & MASK,
                    2 => i32::from(self.a as i16) as u32 & MASK,
                    _ => self.a,
                };
                self.set_sign(self.a);
            }
            0x18 | 0x19 => {
                let value = operand(self);
                match opcode >> 8 & 3 {
                    0 => self.a = value,
                    1 => self.bus_data = value,
                    2 => self.bus_address = value,
                    _ => self.page = value as u16 & 0x7FFF,
                }
            }
            0x1A | 0x1B => {
                let at = self.ram_target(opcode);
                let shift = u32::from(opcode >> 8 & 3) * 8;
                if shift < 24 {
                    let byte = u32::from(ram_index(at).map_or(0, |i| self.ram[i]));
                    self.ram_data = self.ram_data & !(0xFF << shift) | byte << shift;
                }
            }
            0x1C => self.rom_data = self.tables[(self.a & 0x3FF) as usize],
            0x1D => self.rom_data = self.tables[usize::from(opcode & 0x3FF)],
            0x1F => {
                self.page = match opcode >> 8 & 3 {
                    0 => self.page & 0x7F00 | u16::from(low),
                    1 => self.page & 0x00FF | u16::from(low & 0x7F) << 8,
                    _ => self.page,
                }
            }
            0x20 | 0x21 => {
                let value = operand(self);
                self.a = self.add(self.shifted(opcode), value);
            }
            0x22 | 0x23 => {
                let value = operand(self);
                self.a = self.subtract(value, self.shifted(opcode));
            }
            0x24 | 0x25 => {
                let value = operand(self);
                self.a = self.subtract(self.shifted(opcode), value);
            }
            0x26 | 0x27 => {
                let value = operand(self);
                self.product = (signed(self.a) * signed(value)) as u64 & 0xFFFF_FFFF_FFFF;
            }
            0x28..=0x2F => {
                let value = operand(self);
                let shifted = self.shifted(opcode);
                self.a = match opcode >> 11 & 3 {
                    0 => !shifted ^ value,
                    1 => shifted ^ value,
                    2 => shifted & value,
                    _ => shifted | value,
                } & MASK;
                self.set_sign(self.a);
            }
            0x30..=0x37 => {
                let count = operand(self) & 0x1F;
                self.a = self.shift(opcode >> 11 & 3, count);
                self.set_sign(self.a);
            }
            0x38 => match opcode >> 8 & 3 {
                0 => self.write_register(low, self.a),
                1 => self.write_register(low, self.bus_data),
                _ => {}
            },
            0x3A | 0x3B => {
                let at = self.ram_target(opcode);
                let shift = u32::from(opcode >> 8 & 3) * 8;
                if let (Some(index), true) = (ram_index(at), shift < 24) {
                    self.ram[index] = (self.ram_data >> shift) as u8;
                }
            }
            0x3C => {
                std::mem::swap(&mut self.a, &mut self.registers[usize::from(low & 15)]);
            }
            0x3F => self.running = false,
            // NOP and $1C, which waits for the bus: transfers here are immediate.
            _ => {}
        }
    }

    fn jump(&mut self, condition: bool, opcode: u16, map: &MemoryMap) {
        if condition {
            self.pc = opcode as u8;
            self.budget -= 2;
            if opcode & 0x0200 != 0 {
                self.enter_page(map);
            }
        }
    }

    fn call(&mut self, condition: bool, opcode: u16, map: &MemoryMap) {
        if condition {
            self.stack.rotate_right(1);
            self.stack[0] = u32::from(self.current_page) << 8 | u32::from(self.pc);
            self.jump(true, opcode, map);
        }
    }

    fn return_from_call(&mut self, map: &MemoryMap) {
        let target = self.stack[0];
        self.stack.rotate_left(1);
        self.stack[7] = 0;
        self.pc = target as u8;
        self.budget -= 2;
        self.current_page = (target >> 8) as u16 & 0x7FFF;
        self.active = self.load_page(self.current_page, map);
    }

    /// The accumulator shifted left by 0, 1, 8 or 16 as bits 8-9 say.
    fn shifted(&self, opcode: u16) -> u32 {
        self.a << [0, 1, 8, 16][usize::from(opcode >> 8 & 3)] & MASK
    }

    fn set_sign(&mut self, value: u32) {
        self.zero = value & MASK == 0;
        self.negative = value & SIGN != 0;
    }

    fn add(&mut self, left: u32, right: u32) -> u32 {
        let sum = left + right;
        self.carry = sum > MASK;
        self.overflow = !(left ^ right) & (left ^ sum) & SIGN != 0;
        self.set_sign(sum);
        sum & MASK
    }

    /// Sets the flags of `left - right`; carry means no borrow.
    fn subtract(&mut self, left: u32, right: u32) -> u32 {
        let difference = left.wrapping_sub(right);
        self.carry = left >= right;
        self.overflow = (left ^ right) & (left ^ difference) & SIGN != 0;
        self.set_sign(difference);
        difference & MASK
    }

    fn shift(&self, kind: u16, count: u32) -> u32 {
        // Counts above the register's width leave it alone.
        let count = if count > 24 { 0 } else { count };
        let a = self.a;
        MASK & match kind {
            0 => a >> count,
            1 => (signed(a) >> count) as u32,
            2 => a >> count | a << (24 - count),
            _ => a << count,
        }
    }

    fn ram_target(&self, opcode: u16) -> usize {
        let at = if opcode & 0x0400 != 0 {
            self.ram_address + (opcode & 0xFF)
        } else {
            self.a as u16
        };
        usize::from(at & 0xFFF)
    }

    fn read_register(&mut self, number: u8, map: &MemoryMap) -> u32 {
        match number {
            0x00 => self.a,
            0x01 => (self.product >> 24) as u32 & MASK,
            0x02 => self.product as u32 & MASK,
            0x03 => self.bus_data,
            0x08 => self.rom_data,
            0x0C => self.ram_data,
            0x13 => self.bus_address,
            0x1C => u32::from(self.ram_address),
            0x20 => u32::from(self.pc),
            0x28 => u32::from(self.page),
            // Reading these fetches a byte from the cartridge.
            0x2E | 0x2F => {
                let wait = if number == 0x2E {
                    self.rom_wait
                } else {
                    self.ram_wait
                };
                self.budget -= i32::from(wait);
                self.bus_data = u32::from(self.read_bus(self.bus_address, map));
                self.bus_data
            }
            0x50..=0x5F => CONSTANTS[usize::from(number & 15)],
            0x60..=0x7F => self.registers[usize::from(number & 15)],
            _ => 0,
        }
    }

    fn write_register(&mut self, number: u8, value: u32) {
        match number {
            0x00 => self.a = value,
            0x01 => self.product = self.product & u64::from(MASK) | u64::from(value) << 24,
            0x02 => self.product = self.product & !u64::from(MASK) | u64::from(value),
            0x03 => self.bus_data = value,
            0x08 => self.rom_data = value,
            0x0C => self.ram_data = value,
            0x13 => self.bus_address = value,
            0x1C => self.ram_address = value as u16 & 0xFFF,
            0x20 => {
                self.pc = value as u8;
                self.budget -= 2;
            }
            0x28 => self.page = value as u16 & 0x7FFF,
            0x2E | 0x2F => {
                self.budget -= i32::from(self.ram_wait);
                self.write_bus(self.bus_address, self.bus_data as u8);
            }
            0x60..=0x7F => self.registers[usize::from(number & 15)] = value,
            _ => {}
        }
    }

    /// The cartridge as the chip sees it: its own RAM and the ROM.
    pub fn read_bus(&self, address: u32, map: &MemoryMap) -> u8 {
        match own_ram(address) {
            Some(index) => self.ram[index],
            None => map.peek(address),
        }
    }

    pub fn write_bus(&mut self, address: u32, value: u8) {
        if let Some(index) = own_ram(address) {
            self.ram[index] = value;
        }
    }
}

/// The 3 KiB leave a hole at the end of the 4 KiB range.
fn ram_index(at: usize) -> Option<usize> {
    (at < RAM).then_some(at)
}

/// $6000-$6BFF of the system banks.
pub fn own_ram(address: u32) -> Option<usize> {
    (address & 0x40_F000 == 0x6000)
        .then_some(address as usize & 0xFFF)
        .and_then(ram_index)
}

fn signed(value: u32) -> i64 {
    i64::from((value << 8) as i32 >> 8)
}
