//! Small programs for the sound processor, written by hand.

use super::accelerator::Accelerator;
use super::bus::{Bus, Devices};
use super::core::{exception, status, Core};
use super::{control, rom, CONTROL, CPU_CYCLES};
use crate::console::Console;

struct Machine {
    core: Core,
    devices: Devices,
    ram: Vec<u8>,
    aram: Vec<u8>,
}

impl Machine {
    fn new(program: &[u16]) -> Self {
        let mut core = Core::default();
        core.program[..program.len()].copy_from_slice(program);
        core.reset(0);
        core.halted = false;
        Self {
            core,
            devices: Devices::default(),
            ram: vec![0; 0x100],
            aram: vec![0; 0x100],
        }
    }

    fn run(&mut self, cycles: i64) {
        let mut bus = Bus {
            ram: &mut self.ram,
            aram: &mut self.aram,
            devices: &mut self.devices,
        };
        self.core.run(&mut bus, cycles);
    }
}

#[test]
fn a_loop_writes_its_numbers() {
    let mut machine = Machine::new(&[
        0x0080, 0x0010, // the place
        0x009E, 0x0001, // the first number
        0x1105, 0x0007, // five times up to 7
        0x1B1E, // store and go on
        0x7400, // one more
        0x0021, // halt
    ]);
    machine.run(100);
    assert!(machine.core.halted);
    assert_eq!(machine.core.data[0x10..0x16], [1, 2, 3, 4, 5, 0]);
    assert_eq!(machine.core.ar[0], 0x15);
    assert!(machine.core.calls.is_empty() && machine.core.loop_counts.is_empty());
}

#[test]
fn lower_halves_count_without_a_sign_when_the_program_says_so() {
    let product = |mode: u16| {
        // Two factors, the mode, the product, and its move to the accumulator.
        let mut machine =
            Machine::new(&[0x0098, 0xFFFF, 0x0099, 0x0002, mode, 0xA000, 0x6E00, 0x0021]);
        machine.run(100);
        machine.core.ac[0]
    };
    assert_eq!(product(0x8D00), 0x1_FFFE);
    assert_eq!(product(0x8C00), -2);
}

#[test]
fn sums_set_the_flags() {
    let mut core = Core::default();
    assert_eq!(core.sum(-1, 1), 0);
    assert_eq!(
        core.status() & status::ARITHMETIC,
        status::CARRY | status::ZERO | status::TOP_EQUAL
    );
    assert_eq!(core.sum(0x7F_FFFF_FFFF, 1), -0x80_0000_0000);
    let flags = core.status();
    assert_ne!(flags & status::OVERFLOW, 0);
    assert_ne!(flags & status::SIGN, 0);
    assert_ne!(flags & status::ABOVE_32, 0);
    assert_eq!(core.difference(3, 5), -2);
    assert!(core.condition(1) && !core.condition(0));
}

#[test]
fn a_ring_ends_with_its_block() {
    let mut core = Core::default();
    core.wr[0] = 159;
    for (from, by, to) in [
        (0x0AFF, 1, 0x0A60),
        (0x0A60, -1, 0x0AFF),
        (0x0AFC, 8, 0x0A64),
        (0x0A80, 1, 0x0A81),
    ] {
        core.ar[0] = from;
        core.step(0, by);
        assert_eq!(core.ar[0], to, "{from:04X} {by}");
    }
}

#[test]
fn packed_samples_come_out_until_the_end() {
    let mut devices = Devices::default();
    let sound = &mut devices.accelerator;
    // The second predictor repeats the sample before; the steps count four times.
    sound.set_register(0xFFA2, 2048);
    sound.set_register(0xFFD7, 5);
    let aram = [0x12, 0x1F, 0x78, 0];
    let samples: Vec<_> = (0..5).map(|_| sound.next_sample(&aram)).collect();
    let expected = [(4, false), (0, false), (28, false), (-4, true), (0, false)];
    assert_eq!(samples, expected);
    // It goes on from the start when the program sets the sample before.
    sound.set_register(0xFFDC, 0);
    assert_eq!(sound.next_sample(&aram), (0, false));
}

#[test]
fn a_wii_plays_from_its_main_memory() {
    let mut memory = vec![0; crate::model::Model::Wii.memory_bytes()];
    let last = memory.len() - 2;
    memory[last..].copy_from_slice(&[0x12, 0x34]);
    let sound = &mut Accelerator::default();
    // Words; the place is the last one of the second memory.
    sound.set_register(0xFFD1, 0x0A);
    let find = |sound: &mut Accelerator| {
        sound.set_register(0xFFD8, 0x09FF);
        sound.set_register(0xFFD9, 0xFFFF);
    };
    find(sound);
    assert_eq!(sound.read_raw(&memory).0, 0x1234);
    find(sound);
    sound.write_raw(&mut memory, 0x5678);
    assert_eq!(memory[last..], [0x56, 0x78]);
}

#[test]
fn mixers_add_a_voice_with_its_volume() {
    let mixed = |entry: u16| {
        let mut machine = Machine::new(&[]);
        let core = &mut machine.core;
        core.data[0x100..0x120].fill(0x4000);
        core.data[0x200..0x204].copy_from_slice(&[0x4000, 0x0010, 0x8000, 0]);
        // The sum before is one less than nothing.
        core.data[0x300..0x340].fill(0xFFFF);
        core.ar = [0x100, 0x200, 0x300, 0];
        core.ix = [0x100, 0x380, 0, 0];
        core.calls.push(5);
        core.pc = entry;
        machine.run(1);
        assert_eq!(machine.core.pc, 5);
        machine.core
    };
    let plain = mixed(0x81F9);
    assert_eq!(plain.data[0x300..0x302], [0, 0x1FFF]);
    assert_eq!(plain.data[0x33E..0x340], [0, 0x1FFF]);
    assert_eq!(plain.ax_low[0], 0x2000);

    let slope = mixed(0x845D);
    assert_eq!(slope.data[0x33E..0x340], [0, 0x20F7]);
    assert_eq!(slope.data[0x200], 0x4200);

    let two = mixed(0x80E7);
    assert_eq!(two.data[0x300..0x302], [0, 0x1FFF]);
    assert_eq!(two.data[0x380..0x382], [0, 0x4000]);
    assert_eq!(two.ax_high[1], 0x4000);
}

#[test]
fn a_loop_that_waits_for_a_word_costs_nothing() {
    // Reads the mailbox until its top bit is set, then halts.
    let mut machine = Machine::new(&[0x26FE, 0x02C0, 0x8000, 0x029C, 0x0000, 0x0021]);
    machine.run(1_000_000);
    assert!(machine.core.waiting && machine.core.instructions < 20);
    machine.devices.to_dsp.high = 0x8000;
    machine.run(100);
    assert!(machine.core.halted);
}

#[test]
fn the_table_leaves_the_loudness_alone() {
    let table = rom::filters();
    for (place, weights) in table[..0x600].as_chunks::<4>().0.iter().enumerate() {
        let sum: i32 = weights.iter().map(|&w| i32::from(w as i16)).sum();
        assert!((sum - 0x8000).abs() <= 2, "{place}: {sum:X}");
    }
    assert_eq!(table[0x400..0x404], [0, 0x7FFF, 0, 0]);
}

/// Lets the main processor's time pass.
fn pass(console: &mut Console, cycles: u64) {
    console.cpu.slice -= (cycles * CPU_CYCLES) as i32;
    console.run_dsp();
}

fn answer(console: &mut Console) -> u32 {
    let high = u32::from(console.dsp_read(0x5004));
    high << 16 | u32::from(console.dsp_read(0x5006))
}

#[test]
fn a_program_is_loaded_and_answers() {
    let mut console = Console::new();
    // Leaves a word for the main processor, calls it and halts.
    let program = [0x16FC, 0x1234, 0x16FD, 0x5678, 0x16FB, 0x0001, 0x0021];
    for (i, word) in program.into_iter().enumerate() {
        console.ram[0x1000 + i * 2..][..2].copy_from_slice(&u16::to_be_bytes(word));
    }
    console.dsp_write(CONTROL, control::RESET | control::BUILT_IN);
    pass(&mut console, 100);
    assert_eq!(answer(&mut console), 0x8071_FEED);
    assert_eq!(console.dsp_read(0x5004) & 0x8000, 0, "the word was taken");

    let load = [
        (0x80F3_A001, 0x1000),
        (0x80F3_C002, 0x0040),
        (0x80F3_A002, program.len() as u32 * 2),
        (0x80F3_D001, 0x0040),
    ];
    for (what, value) in load {
        for word in [what, value] {
            console.dsp_write(0x5000, (word >> 16) as u16);
            console.dsp_write(0x5002, word as u16);
            pass(&mut console, 100);
        }
    }
    assert_eq!(answer(&mut console), 0x9234_5678);
    let state = console.dsp_read(CONTROL);
    assert_ne!(state & control::DSP_CALLS, 0);
    assert_ne!(state & control::HALT, 0);
    assert!(console.dsp.unknown().is_empty());
}

#[test]
fn an_exception_waits_until_it_is_allowed() {
    let mut machine = Machine::new(&[0; 0x20]);
    machine.core.pc = 0x18;
    machine.core.pending = 1 << exception::SAMPLE_END;
    machine.run(1);
    assert_eq!(machine.core.pc, 0x19);
    machine.core.modes |= status::INTERRUPTS;
    machine.run(1);
    assert_eq!(machine.core.pc, exception::SAMPLE_END as u16 * 2 + 1);
    assert_eq!(machine.core.calls.top(), 0x19);
}

/// Everything that an instruction may change.
#[cfg(not(target_arch = "wasm32"))]
fn everything(machine: &Machine) -> impl PartialEq {
    let (core, devices) = (&machine.core, &machine.devices);
    let stacks = [
        &core.calls,
        &core.values,
        &core.loop_ends,
        &core.loop_counts,
    ];
    (
        (core.pc, core.ar, core.ix, core.wr, core.ac, core.ax_low),
        (core.ax_high, core.product, core.product_m2, core.page),
        (core.status(), core.halted, core.fell_through, core.changes),
        (stacks.map(Clone::clone), core.pending, core.data.clone()),
        (devices.to_cpu.high, devices.to_dsp.high, devices.interrupt),
        devices.unknown.clone(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn every_code_does_the_same_in_its_own_function() {
    let mut machines = [0; 2].map(|_| Machine::new(&[0x1234; 0x20]));
    let mut random = 1u64;
    for code in 0..=u16::MAX {
        let mut number = || {
            random = random.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (random >> 40) as u16
        };
        let numbers: [u16; 16] = std::array::from_fn(|_| number());
        let mut more = [0; 2];
        for (i, machine) in machines.iter_mut().enumerate() {
            let core = &mut machine.core;
            core.pc = 4;
            core.halted = false;
            core.modes = numbers[0] & (status::PLAIN | status::UNSIGNED | status::WIDE);
            core.page = 0;
            for n in 0..4 {
                core.ar[n] = numbers[1 + n] & 0x0FFF;
                core.ix[n] = numbers[5 + n] & 3;
            }
            let wide = |n: usize| i64::from(numbers[n] as i16) << 24 | i64::from(numbers[n + 1]);
            core.ac = [wide(9), wide(11)];
            core.product = wide(13);
            core.ax_low = [numbers[10], numbers[12]];
            core.ax_high = [numbers[15], numbers[14]];
            let mut bus = Bus {
                ram: &mut machine.ram,
                aram: &mut machine.aram,
                devices: &mut machine.devices,
            };
            more[i] = if i == 0 {
                machine.core.execute(&mut bus, code)
            } else {
                machine.core.execute_known(&mut bus, code)
            };
        }
        assert_eq!(more[0], more[1], "{code:04X}");
        let [first, second] = &machines;
        assert!(everything(first) == everything(second), "{code:04X}");
    }
}
