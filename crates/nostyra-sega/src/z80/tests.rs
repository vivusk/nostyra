//! Skipping a waiting loop has to give exactly what running it gives.

use super::{Z80Bus, Z80};

/// 64 KiB of RAM, with a counter at port 0 that moves every 1000 cycles.
struct TestBus {
    memory: Vec<u8>,
    irq: bool,
    changed: bool,
    limit: i32,
}

impl TestBus {
    fn new(program: &[u8]) -> Self {
        let mut memory = vec![0; 0x1_0000];
        memory[..program.len()].copy_from_slice(program);
        Self {
            memory,
            irq: false,
            changed: false,
            limit: i32::MAX,
        }
    }
}

impl Z80Bus for TestBus {
    fn read(&mut self, address: u16, _: i32) -> u8 {
        self.memory[usize::from(address)]
    }
    fn peek(&self, address: u16) -> Option<u8> {
        Some(self.memory[usize::from(address)])
    }
    fn write(&mut self, address: u16, value: u8, _: i32) {
        let cell = &mut self.memory[usize::from(address)];
        self.changed |= *cell != value;
        *cell = value;
    }
    fn input(&mut self, _: u16, now: i32) -> u8 {
        self.limit = self.limit.min((now / 1000 + 1) * 1000);
        (now / 1000) as u8
    }
    fn output(&mut self, _: u16, _: u8, _: i32) {
        self.changed = true;
    }
    fn irq(&self) -> bool {
        self.irq
    }
    fn start_watch(&mut self) {
        self.changed = false;
        self.limit = i32::MAX;
    }
    fn stable_until(&self) -> Option<i32> {
        (!self.changed).then_some(self.limit)
    }
}

fn same_with_and_without_skipping(program: &[u8]) {
    let run = |step: Option<i32>| {
        let mut bus = TestBus::new(program);
        let mut cpu = Z80::new();
        for end in [777, 5000, 20_011, 60_000] {
            match step {
                // Too short a run to skip anything.
                Some(step) => {
                    while cpu.clock < end {
                        cpu.run(&mut bus, end.min(cpu.clock + step));
                    }
                }
                None => cpu.run(&mut bus, end),
            }
        }
        let refresh = cpu.refresh & 0x7F;
        (cpu.r, cpu.pc, cpu.sp, cpu.clock, refresh, bus.memory)
    };
    assert!(run(None) == run(Some(1)), "{program:02X?}");
}

#[test]
fn waiting_loops_are_skipped_without_a_trace() {
    // LD A,(1000h) / OR A / JR Z,back
    same_with_and_without_skipping(&[0x3A, 0, 0x10, 0xB7, 0x28, 0xFA]);
    // Waits for the counter to reach 20, then counts in memory.
    same_with_and_without_skipping(&[
        0xDB, 0, 0xFE, 20, 0x20, 0xFA, 0x21, 0, 0x20, 0x34, 0x18, 0xFD,
    ]);
    // CALL of a routine that changes nothing new: PUSH AF / POP AF / RET, then JP back.
    let mut call = vec![0x31, 0, 0x30, 0xCD, 9, 0, 0xC3, 3, 0];
    call.extend([0xF5, 0xF1, 0xC9]);
    same_with_and_without_skipping(&call);
}

#[test]
fn delays_and_halt_are_skipped_without_a_trace() {
    // LD B,n / DJNZ $ / INC HL / JR start, for a short, a long and the longest delay.
    for count in [1, 2, 100, 0] {
        same_with_and_without_skipping(&[0x06, count, 0x10, 0xFE, 0x23, 0x18, 0xF9]);
    }
    same_with_and_without_skipping(&[0x23, 0x76]);
}

#[test]
fn counting_down_in_a_loop_is_skipped_without_a_trace() {
    for count in [1, 2, 0x180, 0] {
        let [low, high] = u16::to_le_bytes(count);
        // LD rr,n / DEC rr / LD A,one half / OR the other / JR NZ,back / INC (IY) / JR start
        for (load, down, half, or) in [
            (0x01, 0x0B, 0x78, 0xB1),
            (0x01, 0x0B, 0x79, 0xB0),
            (0x11, 0x1B, 0x7A, 0xB3),
            (0x21, 0x2B, 0x7D, 0xB4),
            // These do not look at all of what they count.
            (0x11, 0x1B, 0x7A, 0xB2),
            (0x11, 0x1B, 0x7A, 0xB1),
        ] {
            let pass = [down, half, or];
            let mut program = vec![load, low, high];
            program.extend(pass);
            program.extend([0x20, 0xFB, 0xFD, 0x34, 0, 0x18, 0xF3]);
            same_with_and_without_skipping(&program);
            let mut program = vec![load, low, high];
            program.extend(pass);
            program.extend([0xC2, 3, 0, 0xFD, 0x34, 0, 0x18, 0xF2]);
            same_with_and_without_skipping(&program);
        }
    }
    // SCF / LD C,n / DEC C / JR NZ,back / INC (IY) / JR start, also with (HL) for C.
    for count in [1, 2, 200, 0] {
        for (load, down) in [(0x0E, 0x0D), (0x3E, 0x3D), (0x36, 0x35)] {
            same_with_and_without_skipping(&[
                0x37, load, count, down, 0x20, 0xFD, 0xFD, 0x34, 0, 0x18, 0xF5,
            ]);
        }
    }
}

#[test]
fn an_interrupt_waits_for_the_instruction_after_ei() {
    // IM 1 / EI / INC A / INC A
    let mut bus = TestBus::new(&[0xED, 0x56, 0xFB, 0x3C, 0x3C]);
    bus.irq = true;
    let mut cpu = Z80::new();
    cpu.r[super::A] = 0;
    cpu.run(&mut bus, 17);
    assert_eq!((cpu.r[super::A], cpu.pc), (1, 0x38));
    assert!(!cpu.iff1);
    assert_eq!(bus.memory[usize::from(cpu.sp)], 4);
}
