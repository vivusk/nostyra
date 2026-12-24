use crate::{Bus, Cpu};

/// 64 KiB of RAM that writes down every access.
struct Machine<const DECIMAL: bool> {
    memory: Vec<u8>,
    deadline: i32,
    log: Vec<(char, u16, i32)>,
    went_back: Vec<u16>,
    irq_enabled: Vec<(i32, bool)>,
    irq_disabled: Vec<i32>,
    branched: Vec<i32>,
    /// The clock at which an NMI takes over a vector.
    nmi_at: i32,
    /// A write to this address stops the processor until clock 100.
    waits_at: Option<u16>,
}

impl<const D: bool> Bus for Machine<D> {
    const DECIMAL: bool = D;

    fn deadline(&self) -> i32 {
        self.deadline
    }

    fn code(&mut self, pc: u16) -> u32 {
        let byte = |i| self.memory[usize::from(pc.wrapping_add(i))];
        u32::from_le_bytes([byte(0), byte(1), byte(2), 0])
    }

    fn read(&mut self, address: u16, clock: i32) -> u8 {
        self.log.push(('r', address, clock));
        self.memory[usize::from(address)]
    }

    fn write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        self.log.push(('w', address, clock));
        self.memory[usize::from(address)] = value;
        if self.waits_at == Some(address) {
            100
        } else {
            clock
        }
    }

    fn jumped_back(&mut self, cpu: Cpu, clock: i32) -> i32 {
        self.went_back.push(cpu.pc);
        clock
    }

    fn irq_enabled(&mut self, clock: i32, after_next: bool) {
        self.irq_enabled.push((clock, after_next));
    }

    fn irq_disabled(&mut self, clock: i32) {
        self.irq_disabled.push(clock);
    }

    fn branched(&mut self, clock: i32) {
        self.branched.push(clock);
    }

    fn vector(&mut self, vector: u16, clock: i32) -> u16 {
        if clock > self.nmi_at {
            0xFFFA
        } else {
            vector
        }
    }
}

fn machine<const D: bool>(code: &[u8]) -> (Machine<D>, Cpu) {
    let mut memory = vec![0; 0x1_0000];
    memory[0x0200..0x0200 + code.len()].copy_from_slice(code);
    let machine = Machine {
        memory,
        deadline: 1,
        log: Vec::new(),
        went_back: Vec::new(),
        irq_enabled: Vec::new(),
        irq_disabled: Vec::new(),
        branched: Vec::new(),
        nmi_at: i32::MAX,
        waits_at: None,
    };
    let cpu = Cpu {
        pc: 0x0200,
        s: 0xFD,
        zero: 1,
        ..Cpu::default()
    };
    (machine, cpu)
}

/// Cycles without page crossings and with untaken branches; 0 for the opcodes that stop the
/// chip.
const CYCLES: [u8; 256] = [
    7, 6, 0, 8, 3, 3, 5, 5, 3, 2, 2, 2, 4, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
    6, 6, 0, 8, 3, 3, 5, 5, 4, 2, 2, 2, 4, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
    6, 6, 0, 8, 3, 3, 5, 5, 3, 2, 2, 2, 3, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
    6, 6, 0, 8, 3, 3, 5, 5, 4, 2, 2, 2, 5, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
    2, 6, 2, 6, 3, 3, 3, 3, 2, 2, 2, 2, 4, 4, 4, 4, 2, 6, 0, 6, 4, 4, 4, 4, 2, 5, 2, 5, 5, 5, 5, 5,
    2, 6, 2, 6, 3, 3, 3, 3, 2, 2, 2, 2, 4, 4, 4, 4, 2, 5, 0, 5, 4, 4, 4, 4, 2, 4, 2, 4, 4, 4, 4, 4,
    2, 6, 2, 8, 3, 3, 5, 5, 2, 2, 2, 2, 4, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
    2, 6, 2, 8, 3, 3, 5, 5, 2, 2, 2, 2, 4, 4, 6, 6, 2, 5, 0, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
];

#[test]
fn every_opcode_takes_its_time_and_length() {
    for opcode in 0..=255u8 {
        let cycles = i32::from(CYCLES[usize::from(opcode)]);
        let (mut bus, mut cpu) = machine::<false>(&[opcode, 0x10, 0x03]);
        // Flags so that no branch is taken.
        (cpu.negative, cpu.overflow, cpu.carry, cpu.zero) = match opcode {
            0x10 => (0x80, false, 0, 1),
            0x50 => (0, true, 0, 1),
            0x90 => (0, false, 1, 1),
            _ => (0, false, 0, if opcode == 0xD0 { 0 } else { 1 }),
        };
        let clock = cpu.run(&mut bus, 0);
        assert_eq!(clock, cycles.max(1), "{opcode:02X}");
        // Every access is within the instruction; the last is in its last cycle, except
        // where the chip still works on the address or the registers.
        assert!(bus.log.iter().all(|&(_, _, at)| at > 0 && at <= cycles));
        if cycles == 0 {
            assert_eq!(cpu.pc, 0x0200);
        } else if !matches!(opcode, 0x00 | 0x20 | 0x40 | 0x4C | 0x60 | 0x6C) {
            let length = match opcode & 0x1F {
                0x08 | 0x0A | 0x12 | 0x18 | 0x1A => 1,
                0x0C..=0x0F | 0x19 | 0x1B..=0x1F => 3,
                _ => 2,
            };
            assert_eq!(cpu.pc, 0x0200 + length, "{opcode:02X}");
        }
    }
}

#[test]
fn a_carry_into_the_high_byte_costs_loads_a_cycle() {
    for (opcode, plain) in [
        (0xBD, 4),
        (0xB9, 4),
        (0xB1, 5),
        (0x7D, 4),
        (0xBF, 4),
        (0x1C, 4),
    ] {
        let (mut bus, mut cpu) = machine::<false>(&[opcode, 0xF0, 0x03]);
        bus.memory[0xF0] = 0xF0;
        bus.memory[0xF1] = 0x03;
        (cpu.x, cpu.y) = (0x20, 0x20);
        assert_eq!(cpu.run(&mut bus, 0), plain + 1, "{opcode:02X}");
        let last = &bus.log[bus.log.len() - 2..];
        assert_eq!(last, [('r', 0x0310, plain), ('r', 0x0410, plain + 1)]);
    }
}

#[test]
fn stores_read_first_and_changes_write_twice() {
    let (mut bus, mut cpu) = machine::<false>(&[0x9D, 0x00, 0x03]);
    cpu.run(&mut bus, 0);
    assert_eq!(bus.log, [('r', 0x0300, 4), ('w', 0x0300, 5)]);
    let (mut bus, mut cpu) = machine::<false>(&[0xEE, 0x00, 0x03]);
    cpu.run(&mut bus, 0);
    let log = [('r', 0x0300, 4), ('w', 0x0300, 5), ('w', 0x0300, 6)];
    assert_eq!(bus.log, log);
    assert_eq!(bus.memory[0x0300], 1);
}

#[test]
fn branches() {
    // Taken forwards, taken into another page, taken backwards.
    for (distance, cycles, target) in [(0x10, 3, 0x0212), (0x80, 4, 0x0182), (0xFE, 3, 0x0200)] {
        let (mut bus, mut cpu) = machine::<false>(&[0xD0, distance]);
        assert_eq!(cpu.run(&mut bus, 0), cycles);
        assert_eq!(cpu.pc, target);
        assert_eq!(bus.went_back.is_empty(), distance == 0x10);
    }
}

#[test]
fn indirect_jump_stays_in_the_page() {
    let (mut bus, mut cpu) = machine::<false>(&[0x6C, 0xFF, 0x03]);
    bus.memory[0x03FF] = 0x34;
    bus.memory[0x0300] = 0x12;
    bus.memory[0x0400] = 0x99;
    cpu.run(&mut bus, 0);
    assert_eq!(cpu.pc, 0x1234);
}

#[test]
fn addition_and_subtraction() {
    let (mut bus, start) = machine::<false>(&[]);
    for (a, value, carry) in (0..0x2_0000).map(|i| (i as u8, (i >> 8) as u8, (i >> 16) as u8)) {
        for (opcode, addend) in [(0x69, value), (0xE9, !value)] {
            // The decimal flag must not matter on the NES.
            let mut cpu = start;
            bus.memory[0x0200] = opcode;
            bus.memory[0x0201] = value;
            (cpu.a, cpu.carry, cpu.decimal) = (a, carry, true);
            cpu.run(&mut bus, 0);
            let signed = i16::from(a as i8) + i16::from(addend as i8) + i16::from(carry);
            let unsigned = u16::from(a) + u16::from(addend) + u16::from(carry);
            assert_eq!(cpu.a, unsigned as u8);
            assert_eq!(cpu.carry, u8::from(unsigned > 0xFF));
            assert_eq!(cpu.overflow, i16::from(signed as i8) != signed);
            assert_eq!(cpu.status() & 0x82, status_of(unsigned as u8));
        }
    }
}

fn status_of(value: u8) -> u8 {
    value & 0x80 | if value == 0 { 2 } else { 0 }
}

#[test]
fn decimal_arithmetic() {
    let bcd = |n: u16| (((n / 10 % 10) << 4) | (n % 10)) as u8;
    for (a, value, carry) in (0..20_000u16).map(|i| (i % 100, i / 100 % 100, i / 10_000)) {
        let calculate = |opcode| {
            let (mut bus, mut cpu) = machine::<true>(&[opcode, bcd(value)]);
            (cpu.a, cpu.carry, cpu.decimal) = (bcd(a), carry as u8, true);
            cpu.run(&mut bus, 0);
            (cpu.a, u16::from(cpu.carry))
        };
        let sum = a + value + carry;
        assert_eq!(calculate(0x69), (bcd(sum), sum / 100));
        let difference = 100 + a + carry - value - 1;
        assert_eq!(calculate(0xE9), (bcd(difference), difference / 100));
    }
}

#[test]
fn status_goes_through_the_stack() {
    for status in 0..=255 {
        let (mut bus, mut cpu) = machine::<false>(&[0x08, 0x28]);
        cpu.set_status(status);
        assert_eq!(cpu.status(), status & !0x30);
        let before = cpu.s;
        cpu.run(&mut bus, 0);
        assert_eq!(bus.memory[0x01FD], status | 0x30);
        bus.deadline = 4;
        cpu.run(&mut bus, 3);
        assert_eq!((cpu.status(), cpu.s), (status & !0x30, before));
    }
}

#[test]
fn interrupts_push_and_return() {
    let (mut bus, mut cpu) = machine::<false>(&[0x40]);
    bus.memory[0xFFFA..0xFFFC].copy_from_slice(&[0x00, 0x02]);
    cpu.pc = 0x1234;
    cpu.set_status(0xC1);
    assert_eq!(cpu.interrupt(&mut bus, 0xFFFA, 10), 17);
    assert_eq!((cpu.pc, cpu.irq_off), (0x0200, true));
    assert_eq!(bus.memory[0x01FB..0x01FE], [0xE1, 0x34, 0x12]);
    bus.deadline = 18;
    assert_eq!(cpu.run(&mut bus, 17), 23);
    assert_eq!((cpu.pc, cpu.status(), cpu.s), (0x1234, 0xC1, 0xFD));
    assert_eq!(bus.irq_enabled, [(23, false)]);

    let (mut bus, mut cpu) = machine::<false>(&[0x00]);
    bus.memory[0xFFFE..].copy_from_slice(&[0x00, 0x05]);
    cpu.run(&mut bus, 0);
    assert_eq!(cpu.pc, 0x0500);
    assert_eq!(bus.memory[0x01FB..0x01FE], [0x30, 0x02, 0x02]);
}

#[test]
fn allowing_irqs_is_reported_once() {
    let (mut bus, mut cpu) = machine::<false>(&[0x58, 0x58, 0x78]);
    cpu.irq_off = true;
    bus.deadline = 5;
    cpu.run(&mut bus, 0);
    assert_eq!(bus.irq_enabled, [(2, true)]);
    assert!(cpu.irq_off);
}

#[test]
fn forbidding_irqs_is_reported_once() {
    let (mut bus, mut cpu) = machine::<false>(&[0x78, 0x78]);
    bus.deadline = 4;
    cpu.run(&mut bus, 0);
    assert_eq!(bus.irq_disabled, [2]);
    assert!(bus.irq_enabled.is_empty());
}

#[test]
fn only_short_taken_branches_are_reported() {
    // Not taken, taken, then taken into the next page.
    let (mut bus, mut cpu) = machine::<false>(&[0xF0, 0x00, 0xD0, 0x00, 0xD0, 0x80]);
    cpu.zero = 1;
    bus.deadline = 9;
    assert_eq!(cpu.run(&mut bus, 0), 9);
    assert_eq!(cpu.pc, 0x0186);
    assert_eq!(bus.branched, [5]);
}

#[test]
fn an_nmi_takes_over_a_break() {
    let (mut bus, mut cpu) = machine::<false>(&[0x00]);
    bus.memory[0xFFFA..].copy_from_slice(&[0x00, 0x04, 0, 0, 0x00, 0x05]);
    bus.nmi_at = 3;
    cpu.run(&mut bus, 0);
    assert_eq!(cpu.pc, 0x0400);
    // The status still says that it was a BRK.
    assert_eq!(bus.memory[0x01FB] & 0x10, 0x10);
}

/// Games for the Atari 2600 point the stack at a register that makes the processor wait.
#[test]
fn pushes_can_stop_the_processor() {
    let run = |opcode: u8, waits_at: u16| {
        let (mut bus, mut cpu) = machine::<false>(&[opcode, 0, 3]);
        bus.waits_at = Some(waits_at);
        let clock = cpu.run(&mut bus, 0);
        (clock, bus.log)
    };
    // PHA and PHP end with the push.
    assert_eq!(run(0x48, 0x01FD).0, 100);
    assert_eq!(run(0x08, 0x01FD).0, 100);
    assert_eq!(run(0x48, 0x01FC).0, 3);
    // JSR reads once more afterwards, but writes the second byte without waiting.
    for waits_at in [0x01FD, 0x01FC] {
        let (clock, log) = run(0x20, waits_at);
        assert_eq!(clock, 101);
        assert_eq!(log, [('w', 0x01FD, 4), ('w', 0x01FC, 5)]);
    }
    // BRK reads the handler's address.
    for waits_at in [0x01FD, 0x01FC, 0x01FB] {
        let (clock, log) = run(0x00, waits_at);
        assert_eq!(clock, 102);
        assert_eq!(log[3..], [('r', 0xFFFE, 101), ('r', 0xFFFF, 102)]);
    }
}

#[test]
fn a_stopped_chip_lets_the_time_pass() {
    let (mut bus, mut cpu) = machine::<false>(&[0x02]);
    bus.deadline = 1000;
    assert_eq!(cpu.run(&mut bus, 0), 1000);
}

#[test]
fn only_a_reset_wakes_a_stopped_chip() {
    let (mut bus, mut cpu) = machine::<false>(&[0x02]);
    bus.deadline = 1;
    cpu.run(&mut bus, 0);
    let stopped = cpu;
    for vector in [0xFFFA, 0xFFFE] {
        assert_eq!(cpu.interrupt(&mut bus, vector, 10), 10);
    }
    assert_eq!(cpu, stopped);
    assert_eq!(cpu.reset(&mut bus, 20), 27);
    assert_eq!(cpu.interrupt(&mut bus, 0xFFFE, 27), 34);
}

#[test]
fn undocumented_results() {
    let run = |code: &[u8], a, x| {
        let (mut bus, mut cpu) = machine::<false>(code);
        (cpu.a, cpu.x, cpu.carry) = (a, x, 1);
        cpu.run(&mut bus, 0);
        (cpu, bus)
    };
    let (cpu, _) = run(&[0xCB, 0x05], 0x3F, 0x1C); // SBX
    assert_eq!((cpu.x, cpu.carry), (0x17, 1));
    let (cpu, _) = run(&[0x4B, 0x0F], 0x07, 0); // ALR
    assert_eq!((cpu.a, cpu.carry), (0x03, 1));
    let (cpu, _) = run(&[0x6B, 0xFF], 0x80, 0); // ARR
    assert_eq!((cpu.a, cpu.carry, cpu.overflow), (0xC0, 1, true));
    let (_, bus) = run(&[0x8F, 0x00, 0x03], 0xF0, 0x3C); // SAX
    assert_eq!(bus.memory[0x0300], 0x30);
    let (_, bus) = run(&[0x9F, 0x00, 0x03], 0xFF, 0x0F); // SHA
    assert_eq!(bus.memory[0x0300], 0x04);
}
