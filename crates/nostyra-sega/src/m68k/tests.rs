use super::{M68k, M68kBus, Time, CYCLE};

/// Memory and one status word at 0xC00000 that changes at a known time.
struct TestBus {
    memory: Vec<u16>,
    changes_at: i32,
    status_reads: u32,
    stable: bool,
    level: u8,
}

impl TestBus {
    fn new(program: &[u16]) -> Self {
        let mut memory = vec![0; 0x1000];
        memory[1] = 0x1000;
        memory[3] = 0x200;
        memory[0x78 / 2 + 1] = 0x300;
        memory[0x100..0x100 + program.len()].copy_from_slice(program);
        Self {
            memory,
            changes_at: i32::MAX,
            status_reads: 0,
            stable: true,
            level: 0,
        }
    }
}

impl M68kBus for TestBus {
    fn fetch(&mut self, address: u32, _: &mut Time) -> u16 {
        self.memory[address as usize / 2]
    }
    fn read8(&mut self, address: u32, time: &mut Time) -> u8 {
        self.read16(address, time).to_be_bytes()[address as usize & 1]
    }
    fn read16(&mut self, address: u32, time: &mut Time) -> u16 {
        if address >= 0xC0_0000 {
            self.status_reads += 1;
            return if time.clock >= self.changes_at { 8 } else { 0 };
        }
        self.memory[address as usize / 2]
    }
    fn write8(&mut self, _: u32, _: u8, _: &mut Time) {
        self.stable = false;
    }
    fn write16(&mut self, address: u32, value: u16, _: &mut Time) {
        self.stable = false;
        self.memory[address as usize / 2] = value;
    }
    fn interrupt_level(&self) -> u8 {
        self.level
    }
    fn interrupt_taken(&mut self, _: u8) {
        self.level = 0;
    }
    fn start_watch(&mut self) {
        self.stable = true;
    }
    fn stable_until(&self) -> Option<i32> {
        self.stable.then_some(self.changes_at)
    }
}

fn start(program: &[u16]) -> (M68k, TestBus) {
    let mut bus = TestBus::new(program);
    let mut cpu = M68k::default();
    cpu.reset(&mut bus);
    (cpu, bus)
}

/// Waits until bit 3 of the status is set, then stops at a `BRA *`.
const WAIT: [u16; 6] = [0x3039, 0x00C0, 0x0000, 0x0800, 0x0003, 0x67F4];

#[test]
fn a_waiting_loop_is_skipped_and_ends_at_the_same_time() {
    let mut program = WAIT.to_vec();
    program.push(0x60FE);
    let run = |skip: bool| {
        crate::NO_SKIPPING.set(!skip);
        let (mut cpu, mut bus) = start(&program);
        bus.changes_at = 100_000;
        while cpu.time.pc != 0x20C {
            // In pieces, as the console does it.
            cpu.run(&mut bus, cpu.time.clock + 3420);
        }
        crate::NO_SKIPPING.set(false);
        (cpu.r, cpu.time.clock, bus.status_reads)
    };
    let (skipped, time, reads) = run(true);
    let (all, all_time, all_reads) = run(false);
    assert_eq!((skipped, time), (all, all_time));
    assert!(reads * 4 < all_reads, "{reads} of {all_reads} reads");
}

/// What a program leaves after some time, without and with skipping.
fn both_ways(program: &[u16], until: i32) -> [([u32; 16], u32, i32); 2] {
    [true, false].map(|slow| {
        crate::NO_SKIPPING.set(slow);
        let (mut cpu, mut bus) = start(program);
        bus.changes_at = 100_000;
        cpu.run(&mut bus, until);
        crate::NO_SKIPPING.set(false);
        (cpu.r, cpu.other_sp, cpu.time.clock)
    })
}

#[test]
fn a_waiting_loop_may_count_in_the_other_stack_pointer() {
    // MOVE USP,A0; ADDQ.L #1,A0; MOVE A0,USP; MOVEA.L #0,A0; then wait
    let mut program = vec![0x4E68, 0x5288, 0x4E60, 0x207C, 0, 0];
    program.extend(WAIT);
    program[11] = 0x67E8;
    program.push(0x60FE);
    let [all, skipped] = both_ways(&program, 120_000);
    assert_eq!(all, skipped);
}

#[test]
fn a_delay_ends_with_the_run() {
    // MOVE.W #999,D0; DBRA D0,*
    for until in 700..800 {
        let [all, skipped] = both_ways(&[0x303C, 999, 0x51C8, 0xFFFE], until);
        assert_eq!(all, skipped);
    }
}

#[test]
fn a_delay_of_one_instruction_takes_its_full_time() {
    // MOVE.W #999,D0; DBRA D0,*; NOP
    let (mut cpu, mut bus) = start(&[0x303C, 999, 0x51C8, 0xFFFE, 0x4E71]);
    cpu.run(&mut bus, 8 * CYCLE);
    while cpu.time.pc == 0x204 {
        cpu.run(&mut bus, cpu.time.clock + 500);
    }
    let after_loop = (8 + 999 * 10 + 14) * CYCLE;
    assert_eq!(cpu.r[0], 0xFFFF);
    // The last run may have gone on.
    assert!((cpu.time.clock - after_loop) % (4 * CYCLE) == 0);
    assert!(cpu.time.clock - after_loop < 500 + 4 * CYCLE);
}

#[test]
fn stop_waits_for_an_interrupt() {
    // STOP #$2000
    let (mut cpu, mut bus) = start(&[0x4E72, 0x2000, 0x4E71]);
    cpu.run(&mut bus, 10_000);
    assert!(cpu.stopped);
    assert_eq!(cpu.time.clock, 10_000);
    bus.level = 6;
    // Entering the routine alone takes longer than this.
    cpu.run(&mut bus, 10_001);
    assert!(!cpu.stopped);
    assert_eq!((cpu.mask, cpu.time.pc), (6, 0x300));
    assert_eq!(cpu.time.clock, 10_000 + 44 * CYCLE);
    // RTE goes to the instruction after STOP.
    assert_eq!(bus.memory[(cpu.r[15] / 2 + 2) as usize], 0x204);
}

#[test]
fn flags_of_a_damaged_state_are_flags() {
    // ABCD D1,D0
    let (mut cpu, mut bus) = start(&[0xC101]);
    (cpu.x, cpu.c, cpu.r[0], cpu.r[1]) = (0xFFFF_FFFF, 0xFFFF_FFFE, 0x12, 0x34);
    cpu.limit();
    assert_eq!(cpu.sr() & 0x11, 0x10);
    cpu.step(&mut bus);
    assert_eq!(cpu.r[0], 0x47);
}
