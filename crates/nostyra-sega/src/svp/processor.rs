//! Samsung's SSP1601. An instruction is one word, sometimes with a second one.

use nostyra_core_kit::state_fields;

use super::controller::{Controller, Ports, CONTROL, LOW};

/// Numbers of the registers that instructions name. From 8 on they are external.
const NOWHERE: u16 = 0;
const X: u16 = 1;
const Y: u16 = 2;
const A: u16 = 3;
const STATUS: u16 = 4;
const STACK: u16 = 5;
const PC: u16 = 6;
const PRODUCT: u16 = 7;
const EXTERNAL: u16 = 8;

const ZERO: u16 = 0x2000;
const NEGATIVE: u16 = 0x8000;

type Operation = fn(&mut Processor, &mut Controller, u16);

/// What to do for each value of an instruction's highest seven bits: one jump finds it all.
static OPERATIONS: [Operation; 128] = {
    macro_rules! operations {
        ($($row:literal)*) => {
            [$(
                Processor::operate::<{ $row }>,
                Processor::operate::<{ $row + 1 }>,
                Processor::operate::<{ $row + 2 }>,
                Processor::operate::<{ $row + 3 }>,
                Processor::operate::<{ $row + 4 }>,
                Processor::operate::<{ $row + 5 }>,
                Processor::operate::<{ $row + 6 }>,
                Processor::operate::<{ $row + 7 }>,
            )*]
        };
    }
    operations!(0 8 16 24 32 40 48 56 64 72 80 88 96 104 112 120)
};

/// Loops that wait are not longer than this many words.
const LONGEST: u16 = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Registers {
    x: u16,
    y: u16,
    a: u32,
    /// Without the two flags that follow.
    status: u16,
    /// Negative if bit 31 is set.
    negative: u32,
    /// Set if this is 0.
    zero: u32,
    /// Each points into one of two memories; the last of each four stands for the first words.
    pointers: [u8; 8],
    stack: [u16; 6],
    depth: u8,
}

pub struct Processor {
    registers: Registers,
    pc: u16,
    ram: [[u16; 256]; 2],
    /// Something in `ram` has changed since the last look for a waiting loop.
    changed: bool,
    /// The bits of a pointer that change when it goes round; follows from the status.
    part: u8,
    /// Where the last short jump back went, and the accumulator and pointers then.
    last: (u16, u32, [u8; 8]),
    /// What everything was like if these were already the same the time before, and how
    /// many steps were left then.
    idle: Option<(Registers, Ports, i32)>,
}

state_fields!(Registers: x, y, a, status, negative, zero, pointers, stack, depth);
state_fields!(Processor: registers, pc, ram);

impl Default for Processor {
    fn default() -> Self {
        Self {
            registers: Registers {
                x: 0,
                y: 0,
                a: 0,
                status: 0,
                negative: 0,
                zero: 1,
                pointers: [0; 8],
                stack: [0; 6],
                depth: 0,
            },
            pc: 0x400,
            ram: [[0; 256]; 2],
            changed: false,
            part: 0xFF,
            last: (0, 0, [0; 8]),
            idle: None,
        }
    }
}

impl Processor {
    /// Repairs values from a damaged state.
    pub fn limit(&mut self) {
        self.registers.depth %= 6;
        self.registers.status &= !(ZERO | NEGATIVE);
        self.set_part();
    }

    pub fn run(&mut self, outside: &mut Controller, steps: i32) {
        // The other side may have written something.
        self.idle = None;
        let mut left = steps;
        while left > 0 {
            let from = self.pc;
            self.step(outside);
            left -= 1;
            if from.wrapping_sub(self.pc) < LONGEST {
                if let Some(length) = self.waits(outside, left) {
                    // Leave out whole passes, so that the program is where it would be.
                    left %= length;
                }
            }
        }
    }

    /// Whether everything is as it was when the program last came here. It will then stay in
    /// this loop, of so many steps, until the 68000 writes something.
    fn waits(&mut self, outside: &mut Controller, left: i32) -> Option<i32> {
        let last = (self.pc, self.registers.a, self.registers.pointers);
        if self.last != last {
            self.last = last;
            self.idle = None;
            return None;
        }
        let changed = self.changed || outside.changed || !crate::skipping();
        (self.changed, outside.changed) = (false, false);
        let old = self.idle.replace((self.registers, outside.ports, left))?;
        let same = !changed && (old.0, old.1) == (self.registers, outside.ports);
        same.then_some(old.2 - left)
    }

    #[inline(always)]
    fn fetch(&mut self, outside: &Controller) -> u16 {
        let word = outside.program[usize::from(self.pc)];
        self.pc = self.pc.wrapping_add(1);
        word
    }

    #[inline(always)]
    fn step(&mut self, outside: &mut Controller) {
        let opcode = self.fetch(outside);
        OPERATIONS[usize::from(opcode >> 9)](self, outside, opcode);
    }

    /// Carries out an instruction whose highest seven bits are `KIND`.
    fn operate<const KIND: u16>(&mut self, outside: &mut Controller, opcode: u16) {
        let (to, from) = (opcode >> 4 & 0xF, opcode & 0xF);
        match KIND {
            0x00 => self.load(outside, to, from),
            0x01 => {
                let value = *self.indirect(opcode);
                self.write(outside, to, value);
            }
            0x02 => {
                let value = self.read(outside, to, false);
                self.store(opcode, value);
            }
            // The document leaves this one out; its place follows from the calculations.
            0x03 => {
                let value = self.ram[bank(opcode)][usize::from(opcode & 0xFF)];
                self.write(outside, A, value);
            }
            0x04 => {
                let value = self.fetch(outside);
                self.write(outside, to, value);
            }
            0x05 => {
                let value = self.program_word(outside, opcode);
                self.write(outside, to, value);
            }
            0x06 => {
                let value = self.fetch(outside);
                self.store(opcode, value);
            }
            0x07 => {
                let value = (self.registers.a >> 16) as u16;
                self.set(bank(opcode), opcode as u8, value);
            }
            0x09 => {
                let value = self.registers.pointers[pointer(opcode)];
                self.write(outside, to, value.into());
            }
            0x0A => {
                let value = self.read(outside, to, false);
                self.registers.pointers[pointer(opcode)] = value as u8;
            }
            0x0C..=0x0F => {
                self.registers.pointers[usize::from(opcode >> 8 & 7)] = opcode as u8;
            }
            // Calls and jumps.
            0x24 | 0x26 => {
                let target = self.fetch(outside);
                if self.condition(opcode) {
                    if KIND == 0x24 {
                        self.push(self.pc);
                    }
                    self.pc = target;
                }
            }
            0x25 => {
                let value = outside.program[(self.registers.a >> 16) as usize];
                self.write(outside, to, value);
            }
            0x48 if self.condition(opcode) => self.modify(opcode & 7),
            // Multiply, and work off the last product.
            0x1B => {
                self.set_a(self.registers.a.wrapping_sub(self.product()));
                self.load_factors(opcode);
            }
            0x4B => {
                self.set_a(self.registers.a.wrapping_add(self.product()));
                self.load_factors(opcode);
            }
            0x5B => {
                self.set_a(0);
                self.load_factors(opcode);
            }
            _ => self.calculate::<KIND>(outside, opcode),
        }
    }

    /// The operation is in the highest three bits, how to find the operand in the next four.
    #[inline(always)]
    fn calculate<const KIND: u16>(&mut self, outside: &mut Controller, opcode: u16) {
        let operation = KIND >> 4;
        if matches!(operation, 0 | 2) {
            return;
        }
        let high = |value: u16| u32::from(value) << 16;
        let value = match KIND & 0xF {
            0 => match opcode & 0xF {
                A => self.registers.a,
                PRODUCT => self.product(),
                register => high(self.read(outside, register, false)),
            },
            1 => high(*self.indirect(opcode)),
            3 => high(self.ram[bank(opcode)][usize::from(opcode & 0xFF)]),
            4 => high(self.fetch(outside)),
            5 => high(self.program_word(outside, opcode)),
            9 => high(self.registers.pointers[pointer(opcode)].into()),
            12 => high(opcode & 0xFF),
            _ => return,
        };
        let a = self.registers.a;
        match operation {
            1 => self.set_a(a.wrapping_sub(value)),
            3 => self.set_flags(a.wrapping_sub(value)),
            4 => self.set_a(a.wrapping_add(value)),
            5 => self.set_a(a & value),
            6 => self.set_a(a | value),
            _ => self.set_a(a ^ value),
        }
    }

    fn modify(&mut self, operation: u16) {
        let a = self.registers.a as i32;
        let new = match operation {
            2 => a >> 1,
            3 => a << 1,
            6 => a.wrapping_neg(),
            7 => a.wrapping_abs(),
            _ => return,
        };
        self.set_a(new as u32);
    }

    #[inline(always)]
    fn condition(&self, opcode: u16) -> bool {
        let wanted = opcode & 0x100 != 0;
        let flag = match opcode >> 4 & 0xF {
            0 => return true,
            5 => self.registers.zero == 0,
            7 => self.registers.negative >> 31 != 0,
            // Others exist, but no program uses them.
            _ => return false,
        };
        flag == wanted
    }

    #[inline(always)]
    fn set_a(&mut self, value: u32) {
        self.registers.a = value;
        self.set_flags(value);
    }

    #[inline(always)]
    fn set_flags(&mut self, value: u32) {
        self.registers.negative = value;
        self.registers.zero = value;
    }

    fn status(&self) -> u16 {
        let registers = &self.registers;
        let zero = if registers.zero == 0 { ZERO } else { 0 };
        registers.status | (registers.negative >> 16) as u16 & NEGATIVE | zero
    }

    fn set_status(&mut self, value: u16) {
        let registers = &mut self.registers;
        registers.status = value & !(ZERO | NEGATIVE);
        registers.negative = u32::from(value & NEGATIVE) << 16;
        registers.zero = u32::from(value & ZERO == 0);
        self.set_part();
    }

    /// The lowest three bits make pointers go round in a part of the memory.
    fn set_part(&mut self) {
        self.part = match self.registers.status & 7 {
            0 => 0xFF,
            bits => (1 << bits) - 1,
        };
    }

    #[inline(always)]
    fn product(&self) -> u32 {
        let [x, y] = [self.registers.x, self.registers.y].map(|factor| i32::from(factor as i16));
        (x * y).wrapping_mul(2) as u32
    }

    #[inline(always)]
    fn load_factors(&mut self, opcode: u16) {
        self.registers.x = *self.cell(0, opcode & 3, opcode >> 2 & 3);
        self.registers.y = *self.cell(1, opcode >> 4 & 3, opcode >> 6 & 3);
    }

    /// The memory cell that an instruction names with a pointer; moves the pointer.
    #[inline(always)]
    fn cell(&mut self, bank: usize, number: u16, way: u16) -> &mut u16 {
        let at = if number == 3 {
            way as u8
        } else {
            let pointer = &mut self.registers.pointers[bank * 4 + usize::from(number)];
            let at = *pointer;
            let part = self.part;
            *pointer = match way {
                0 => at,
                1 => at.wrapping_add(1),
                2 => at & !part | at.wrapping_sub(1) & part,
                _ => at & !part | at.wrapping_add(1) & part,
            };
            at
        };
        &mut self.ram[bank][usize::from(at)]
    }

    #[inline(always)]
    fn indirect(&mut self, opcode: u16) -> &mut u16 {
        self.cell(bank(opcode), opcode & 3, opcode >> 2 & 3)
    }

    #[inline(always)]
    fn store(&mut self, opcode: u16, value: u16) {
        let old = std::mem::replace(self.indirect(opcode), value);
        self.changed |= old != value;
    }

    fn set(&mut self, bank: usize, at: u8, value: u16) {
        let old = std::mem::replace(&mut self.ram[bank][usize::from(at)], value);
        self.changed |= old != value;
    }

    /// A word of the program that a memory cell points to; the cell then moves on.
    fn program_word(&mut self, outside: &Controller, opcode: u16) -> u16 {
        self.changed = true;
        let cell = self.indirect(opcode);
        let value = outside.program[usize::from(*cell)];
        *cell = cell.wrapping_add(1);
        value
    }

    fn load(&mut self, outside: &mut Controller, to: u16, from: u16) {
        match (to, from) {
            (NOWHERE, NOWHERE) => {}
            (A, PRODUCT) => self.registers.a = self.product(),
            (NOWHERE, _) => {
                self.read(outside, from, true);
            }
            (_, NOWHERE) if to >= EXTERNAL => self.write_external(outside, to, 0xFFFF, true),
            _ => {
                let value = self.read(outside, from, false);
                self.write(outside, to, value);
            }
        }
    }

    #[inline]
    fn read(&mut self, outside: &mut Controller, register: u16, empty: bool) -> u16 {
        match register {
            X => self.registers.x,
            Y => self.registers.y,
            A => (self.registers.a >> 16) as u16,
            _ => self.read_other(outside, register, empty),
        }
    }

    #[inline(never)]
    fn read_other(&mut self, outside: &mut Controller, register: u16, empty: bool) -> u16 {
        let registers = &mut self.registers;
        match register {
            ..EXTERNAL => match register {
                STATUS => self.status(),
                STACK => {
                    registers.depth = (registers.depth + 5) % 6;
                    registers.stack[usize::from(registers.depth)]
                }
                PC => self.pc,
                PRODUCT => (self.product() >> 16) as u16,
                _ => 0xFFFF,
            },
            _ => match usize::from(register - EXTERNAL) {
                LOW if empty => {
                    outside.forget_control();
                    0
                }
                LOW => registers.a as u16,
                CONTROL => outside.read(CONTROL, registers.status, empty),
                port => outside.read(port, registers.status, empty),
            },
        }
    }

    #[inline]
    fn write(&mut self, outside: &mut Controller, register: u16, value: u16) {
        let registers = &mut self.registers;
        match register {
            X => registers.x = value,
            Y => registers.y = value,
            A => registers.a = registers.a & 0xFFFF | u32::from(value) << 16,
            _ => self.write_other(outside, register, value),
        }
    }

    #[inline(never)]
    fn write_other(&mut self, outside: &mut Controller, register: u16, value: u16) {
        match register {
            ..=A | PRODUCT => {}
            STATUS => self.set_status(value),
            STACK => self.push(value),
            PC => self.pc = value,
            _ => self.write_external(outside, register, value, false),
        }
    }

    fn write_external(&mut self, outside: &mut Controller, to: u16, value: u16, empty: bool) {
        match usize::from(to - EXTERNAL) {
            LOW if empty => outside.forget_control(),
            LOW => self.registers.a = self.registers.a & 0xFFFF_0000 | u32::from(value),
            port => outside.write(port, value, self.registers.status, empty),
        }
    }

    fn push(&mut self, value: u16) {
        let registers = &mut self.registers;
        registers.stack[usize::from(registers.depth)] = value;
        registers.depth = (registers.depth + 1) % 6;
    }
}

/// Which of the two memories an instruction means.
fn bank(opcode: u16) -> usize {
    usize::from(opcode >> 8 & 1)
}

/// The number of the pointer that an instruction means.
fn pointer(opcode: u16) -> usize {
    usize::from(opcode >> 6 & 4 | opcode & 3)
}
