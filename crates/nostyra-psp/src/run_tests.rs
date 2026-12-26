//! Random programs: the main loop has to do exactly what single steps do, wherever a run is
//! cut, and on every kind of computer.

use super::*;
use crate::decode::{is_prefix, is_vector};
use crate::memory::MemoryBox;
use crate::op::LO;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }
    /// A register, but not those that hold addresses.
    fn register(&mut self) -> u32 {
        self.below(14)
    }
    /// Numbers of which some are special.
    fn float(&mut self) -> u32 {
        match self.below(16) {
            0 => 0,
            1 => 1 << 31,
            2 => 0x7F80_0000,
            3 => 0x7FC0_1234,
            4 => self.next(),
            5 => self.next() & 0x807F_FFFF,
            _ => (self.below(200) as f32 / 7.0 - 9.0).to_bits(),
        }
    }
}

const CODE: usize = 0x1000 - 0x80;
const DATA: u32 = 0x0880_0000;
/// Registers with the address of data, of the program, and a counter.
const DATA_REGISTER: u32 = 20;
const LENGTH: usize = 96;

fn vector_opcode(random: &mut Random) -> u32 {
    let size = random.below(4);
    let base = (size & 1) << 7 | (size >> 1) << 15 | random.next() & 0x007F_7F7F;
    match random.below(12) {
        0 => 0x18 << 26 | random.below(2) << 23 | base,
        1 | 2 => 0x19 << 26 | [0, 1, 2, 4][random.below(4) as usize] << 23 | base,
        3 => 0x1B << 26 | [0, 2, 3, 5, 6, 7][random.below(6) as usize] << 23 | base,
        4 => 0x34 << 26 | base & 0xFFFF | random.below(32) << 16,
        5 => 0x34 << 26 | base & 0xFFFF | random.below(0x60) << 16,
        6 => 0x34 << 26 | base & 0xFFFF | (16 + random.below(6)) << 21 | random.below(31) << 16,
        7 => 0xDC00_0000 | random.next() & 0xF_FFFF | random.below(3) << 24,
        8 => 0xDF00_0000 | random.next() & 0xFF_FFFF,
        9 => 0x3C << 26 | random.below(4) << 23 | base | 0x8000,
        10 => 0x3C << 26 | 0x808080 & 0x8080 | base & 0x7F_7F7F,
        _ => 0x3C << 26 | [4, 5][random.below(2) as usize] << 23 | base | 0x8000,
    }
}

fn opcode(random: &mut Random, at: usize) -> u32 {
    let (d, s, t) = (random.register(), random.register(), random.register());
    let immediate = random.next() & 0xFFFF;
    let offset = random.below(64) * 4;
    let memory = |op: u32, offset: u32| op << 26 | DATA_REGISTER << 21 | t << 16 | offset;
    match random.below(20) {
        0..=2 => {
            let function = [
                0x00, 0x02, 0x03, 0x04, 0x06, 0x07, 0x0A, 0x0B, 0x10, 0x11, 0x12, 0x13, 0x16, 0x17,
                0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27,
                0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F,
            ][random.below(34) as usize];
            let shift = random.below(32);
            s << 21 | t << 16 | d << 11 | shift << 6 | function
        }
        3..=5 => (8 + random.below(8)) << 26 | s << 21 | t << 16 | immediate,
        6 => {
            let (low, size) = (random.below(32), random.below(32));
            let ins = random.below(2);
            let high = if ins == 1 { low.max(size) } else { size };
            0x1F << 26 | s << 21 | t << 16 | high << 11 | low << 6 | ins * 4
        }
        7 => {
            let what = [2, 3, 0x10, 0x14, 0x18][random.below(5) as usize];
            0x1F << 26 | t << 16 | d << 11 | what << 6 | 0x20
        }
        8 | 9 => memory(
            [0x23, 0x2B, 0x31, 0x39, 0x23][random.below(5) as usize],
            offset,
        ),
        10 => memory(
            [
                0x20, 0x21, 0x22, 0x24, 0x25, 0x26, 0x28, 0x29, 0x2A, 0x2E, 0x38, 0x30,
            ][random.below(12) as usize],
            offset
                + if random.below(4) == 0 {
                    0
                } else {
                    random.below(4) & !1
                },
        ),
        11 => memory([0x32, 0x3A][random.below(2) as usize], offset),
        12 => {
            let op = [0x36, 0x3E, 0x35, 0x3D][random.below(4) as usize];
            memory(op, offset & if op & 1 == 0 { !15 } else { !0 }) | random.below(2)
        }
        13 | 14 => {
            let function = [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 36][random.below(13) as usize];
            0x11 << 26 | 16 << 21 | t << 16 | s << 11 | d << 6 | function
        }
        15 => match random.below(6) {
            0 => 0x11 << 26 | t << 16 | s << 11,
            1 => 0x11 << 26 | 4 << 21 | t << 16 | s << 11,
            2 => 0x11 << 26 | 20 << 21 | s << 11 | d << 6 | 32,
            3 => 0x12 << 26 | [3, 7][random.below(2) as usize] << 21 | t << 16 | random.below(256),
            _ => 0x11 << 26 | 16 << 21 | t << 16 | s << 11 | 48 | random.below(16),
        },
        16 | 17 => vector_opcode(random),
        _ => {
            // Only forward, so that every program ends.
            let left = LENGTH - at;
            let distance = 1 + random.below(left.min(12) as u32);
            let branch = match random.below(10) {
                0..=5 => ([4, 5, 6, 7, 0x14, 0x15, 0x16, 0x17][random.below(8) as usize]) << 26,
                6 => {
                    let how = [0, 1, 2, 3, 16, 17][random.below(6) as usize];
                    return 1 << 26 | s << 21 | how << 16 | distance;
                }
                7 => return 0x11 << 26 | 8 << 21 | random.below(4) << 16 | distance,
                8 => return 0x12 << 26 | 8 << 21 | random.below(24) << 16 | distance,
                _ => {
                    let target = CODE as u32 / 4 + at as u32 + 1 + distance;
                    return (2 + random.below(2)) << 26 | 0x0200_0000 | target;
                }
            };
            let t = if branch >> 27 & 1 != 0 { 0 } else { t };
            branch | s << 21 | if random.below(2) == 0 { t << 16 } else { 0 } | distance
        }
    }
}

struct Machine {
    cpu: Cpu,
    memory: MemoryBox,
    bus: Bus,
    clock: u64,
}

impl Machine {
    fn new() -> Self {
        Self {
            cpu: Cpu::new(),
            memory: MemoryBox::new(),
            bus: Bus::new(),
            clock: 0,
        }
    }

    fn set(&mut self, program: &[u32], random: &mut Random) {
        let code: Vec<u8> = program.iter().flat_map(|op| op.to_le_bytes()).collect();
        self.memory.parts().write(CODE, &code);
        let data: Vec<u8> = (0..128)
            .flat_map(|_| random.float().to_le_bytes())
            .collect();
        self.memory
            .parts()
            .write(DATA as usize - RAM_START as usize, &data);
        self.cpu = Cpu::new();
        for register in 1..32 {
            self.cpu.r[register] = if random.below(3) == 0 {
                random.next()
            } else {
                random.below(9).wrapping_sub(4)
            };
            self.cpu.f[register] = random.float();
        }
        for register in &mut self.cpu.v {
            *register = random.float();
        }
        self.cpu.r[DATA_REGISTER as usize] = DATA;
        self.cpu.pc = RAM_START + CODE as u32;
        self.clock = 0;
    }

    fn run(&mut self, limit: u64) -> Exit {
        let memory = self.memory.parts();
        run(&mut self.cpu, memory, &mut self.bus, &mut self.clock, limit)
    }

    /// One instruction, or a jump with the one behind it.
    fn step(&mut self) -> Option<Exit> {
        let at = (self.cpu.pc - RAM_START) as usize / 4;
        let mut memory = self.memory.parts();
        self.clock += cost_apart(&memory, at);
        match run_apart(at, &mut self.cpu, &mut memory, &mut self.bus) {
            Way::Next(next) => {
                self.cpu.pc = next;
                None
            }
            Way::Leave(next, exit) => {
                self.cpu.pc = next;
                Some(exit)
            }
        }
    }

    /// All that a program can see, as one number.
    fn sum(&self) -> u64 {
        let cpu = &self.cpu;
        let data = &self.memory.ram[(DATA - RAM_START) as usize..][..512];
        // What nobody reads does not count.
        let registers = cpu.r.iter().enumerate();
        let registers = registers.filter(|(i, _)| (1..32).contains(i) || (33..=LO).contains(i));
        registers
            .map(|(_, value)| *value)
            .chain(cpu.f)
            .chain(cpu.v)
            .chain(cpu.vc)
            .chain([cpu.fcr31, cpu.pc, self.clock as u32])
            .chain(data.iter().map(|byte| u32::from(*byte)))
            .fold(0xCBF2_9CE4_8422_2325, |sum, value| {
                (sum ^ u64::from(value))
                    .wrapping_mul(0x0000_0100_0000_01B3)
                    .rotate_left(5)
            })
    }
}

fn program(random: &mut Random) -> Vec<u32> {
    let mut program = Vec::new();
    for at in 0..LENGTH {
        let mut op = opcode(random, at);
        let before = program.last().copied().unwrap_or(0);
        // Jumps behind jumps are not defined.
        while decode(before, false).kind() == k::Slot && decode(op, false).kind() == k::Slot {
            op = opcode(random, at);
        }
        // Prefixes stand right in front of what they change: the decoder relies on it.
        while is_prefix(before) && !is_vector(op) {
            op = vector_opcode(random);
        }
        program.push(op);
    }
    // Uses up a prefix at the end: vzero.s.
    program.push(0xD006_0000);
    program.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    program.push(0x0000_004C | 7 << 6);
    program
}

#[test]
fn runs_do_what_single_steps_do() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let (mut fast, mut slow) = (Machine::new(), Machine::new());
    let mut all = 0_u64;
    for number in 0..4000 {
        let program = program(&mut random);
        let start = random.0;
        fast.set(&program, &mut random);
        random.0 = start;
        slow.set(&program, &mut random);
        let exit = loop {
            if let Some(exit) = slow.step() {
                break exit;
            }
        };
        assert!(matches!(exit, Exit::Call(_)), "program {number}: {exit:?}");
        // The second time, the code is known already, and it is left in between.
        for limit in [u64::MAX, 40, 1] {
            random.0 = start;
            if limit != u64::MAX {
                let known = CODE / 4 - 1..CODE / 4 + 2 * LENGTH;
                let ops = fast.memory.ops[known.clone()].to_vec();
                fast.set(&program, &mut random);
                fast.memory.ops[known.clone()].copy_from_slice(&ops);
                let marks = known.start * 4 / 64..known.end * 4 / 64 + 1;
                fast.memory.marks[marks].fill(crate::memory::CODE);
            }
            let mut until = limit;
            let last = loop {
                let last = fast.run(until);
                if last != Exit::Event {
                    break last;
                }
                until = fast.clock + limit;
            };
            assert_eq!(last, exit, "program {number}");
            if fast.sum() != slow.sum() {
                for i in 1..35 {
                    if i != 32 && fast.cpu.r[i] != slow.cpu.r[i] {
                        println!("r{i}: {:08x} {:08x}", fast.cpu.r[i], slow.cpu.r[i]);
                    }
                }
                for i in 0..128 {
                    if fast.cpu.v[i] != slow.cpu.v[i] {
                        println!("v{i}: {:08x} {:08x}", fast.cpu.v[i], slow.cpu.v[i]);
                    }
                }
                println!("time {} {}", fast.clock, slow.clock);
                panic!("program {number} differs at limit {limit}: {program:08x?}");
            }
        }
        random.0 = start.wrapping_add(number) | 1;
        random.next();
        all = all.rotate_left(1) ^ slow.sum();
    }
    // The same on ARM, Intel and WebAssembly.
    assert_eq!(all, 0x28AC_EE71_AF5A_9BFC, "{all:#x}");
}

#[test]
fn quick_vector_instructions_are_right() {
    let mut random = Random(77);
    let mut machine = Machine::new();
    let mut quick = 0;
    for _ in 0..200_000 {
        let opcode = vector_opcode(&mut random);
        let op = decode(opcode, false);
        if op.kind() == k::Vfpu || opcode >> 26 == 0x37 {
            continue;
        }
        quick += 1;
        for register in &mut machine.cpu.v {
            *register = random.float();
        }
        let mut other = machine.cpu.clone();
        crate::vfpu::run(&mut other, opcode);
        let mut memory = machine.memory.parts();
        plain::run(op, 1, &mut machine.cpu, &mut memory, &mut machine.bus);
        assert_eq!(machine.cpu.v, other.v, "{opcode:08x} {}", op.kind());
    }
    assert!(quick > 20_000);
}

/// Runs a few instructions and gives the value of register 2.
fn result(program: &[u32], registers: &[(usize, u32)]) -> u32 {
    let mut machine = Machine::new();
    let mut code = program.to_vec();
    code.push(0x0000_000C);
    machine.set(&code, &mut Random(5));
    for &(register, value) in registers {
        machine.cpu.r[register] = value;
    }
    assert_eq!(machine.run(u64::MAX), Exit::Call(0));
    machine.cpu.r[2]
}

#[test]
fn instructions_do_what_the_documents_say() {
    let value = [(4, 0x8765_4321), (5, 0xFFFF_FFF0)];
    // ext r2, r4, 8, 12; ins r2, r4, 4, 8 into 0.
    assert_eq!(result(&[0x7C82_5A00], &value), 0x543);
    assert_eq!(result(&[0x0000_1021, 0x7C82_5904], &value), 0x210);
    // seb, seh, wsbh, wsbw, bitrev.
    assert_eq!(result(&[0x7C04_1420], &value), 0x21);
    assert_eq!(result(&[0x7C04_1620], &value), 0x4321);
    assert_eq!(result(&[0x7C04_10A0], &value), 0x6587_2143);
    assert_eq!(result(&[0x7C04_10E0], &value), 0x2143_6587);
    assert_eq!(result(&[0x7C04_1520], &value), 0x84C2_A6E1);
    // rotr by 4, clz, max, min.
    assert_eq!(result(&[0x0024_1102], &value), 0x1876_5432);
    assert_eq!(result(&[0x00A0_1017], &value), 28);
    assert_eq!(result(&[0x0085_102C], &value), 0xFFFF_FFF0);
    assert_eq!(result(&[0x0085_102D], &value), 0x8765_4321);
    // mult r4, r5; mfhi r2.
    assert_eq!(result(&[0x0085_0018, 0x0000_1010], &value), 7);
    // sw r4, 0(r20); lwl r2, 1(r20); lwr r2, 3(r20) after r2 = r5.
    let store = 0xAE84_0000;
    assert_eq!(
        result(&[store, 0x00A0_1021, 0x8A82_0001], &value),
        0x4321_FFF0
    );
    assert_eq!(
        result(&[store, 0x00A0_1021, 0x9A82_0003], &value),
        0xFFFF_FF87
    );
}
