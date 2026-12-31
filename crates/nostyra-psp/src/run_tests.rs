//! Random programs: the main loop has to do exactly what single steps do, wherever a run is
//! cut, and on every kind of computer.

#[path = "../tests/random/opcodes.rs"]
mod opcodes;

use super::*;
use crate::memory::MemoryBox;
use crate::op::LO;
use opcodes::{body, vector_opcode, Random, DATA_REGISTER};

const CODE: usize = 0x1000 - 0x80;
const DATA: u32 = 0x0880_0000;
const LENGTH: usize = 96;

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
    let mut program = body(random, LENGTH, RAM_START + CODE as u32);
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
    assert_eq!(all, 0x7E70_D4FE_DFCB_D000, "{all:#x}");
}

#[test]
fn a_write_behind_a_page_leaves_the_jump_at_its_end() {
    let mut machine = Machine::new();
    let page = 4 * crate::code::PAGE;
    // jr r4; addiu r2, r2, 1 at the end of one page, and a call at the start of the next one.
    let end = [0x0080_0008_u32, 0x2442_0001].map(u32::to_le_bytes);
    let call = 0x0000_000C_u32.to_le_bytes();
    let mut memory = machine.memory.parts();
    memory.write(2 * page - 8, end.as_flattened());
    memory.write(2 * page, &call);
    for i in 0..3_u32 {
        machine.cpu.r[4] = RAM_START + 2 * page as u32;
        machine.cpu.pc = RAM_START + 2 * page as u32 - 8;
        assert_eq!(machine.run(u64::MAX), Exit::Call(0));
        assert_eq!(machine.cpu.r[2], i + 1);
        machine.memory.parts().write(2 * page, &call);
    }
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
        plain::run::<false>(op, 1, &mut machine.cpu, &mut memory, &mut machine.bus);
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

/// `vpfxs [y, x, z, w]`, then so many instructions that do nothing, `vmov.p c10, c00`, and a
/// call.
fn swap(distance: usize) -> Vec<u32> {
    let mut program = vec![0xDC00_00E1];
    program.extend(std::iter::repeat_n(0, distance));
    program.extend([0xD000_0081, 0x0000_000C]);
    program
}

#[test]
fn prefixes_do_not_depend_on_what_was_decoded_before() {
    let start = RAM_START + CODE as u32;
    // Also where the prefix is in another piece of memory than what it changes.
    for (lead, distance) in (0..16).flat_map(|lead| (0..12).map(move |i| (lead, i))) {
        let mut code = vec![0; lead];
        code.extend(swap(distance));
        let vector = start + 4 * (lead + 1 + distance) as u32;
        let results = [0, 1, 2].map(|way| {
            let mut machine = Machine::new();
            machine.set(&code, &mut Random(9));
            let mut first = machine.cpu.clone();
            if way == 1 {
                // Something has jumped to the vector instruction before.
                machine.cpu.pc = vector;
                machine.run(u64::MAX);
            } else if way == 2 {
                // There was no prefix before.
                machine.memory.parts().write(CODE + 4 * lead, &[0; 4]);
                machine.run(u64::MAX);
                let prefix = code[lead].to_le_bytes();
                machine.memory.parts().write(CODE + 4 * lead, &prefix);
            }
            first.pc = start;
            machine.cpu = first;
            assert_eq!(machine.run(u64::MAX), Exit::Call(0));
            (machine.cpu.v, machine.cpu.vc)
        });
        assert!(results[0] == results[1], "way 1, {lead}, {distance}");
        assert!(results[0] == results[2], "way 2, {lead}, {distance}");
        if distance == 0 {
            // It has done what it should, and is used up.
            let (v, vc) = results[0];
            assert_eq!([v[4], v[5]], [v[1], v[0]]);
            assert_eq!(vc[0], 0xE4);
        }
    }
}

/// Instructions go on to the next one's function. Those have to be jumps and not calls, or else
/// a program that never waits fills the stack.
#[test]
fn long_programs_need_no_stack() {
    let run = || {
        // addiu r4, r4, -1; bne r4, r0, back; addiu r2, r2, 1.
        let program = [0x2484_FFFF, 0x1480_FFFE, 0x2442_0001];
        assert_eq!(result(&program, &[(2, 0), (4, 3_000_000)]), 3_000_000);
    };
    let small = std::thread::Builder::new().stack_size(1 << 20);
    small.spawn(run).unwrap().join().unwrap();
}
