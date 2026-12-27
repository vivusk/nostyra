//! Translated programs against the interpreter, with programs made at random.
#![allow(unsafe_code)]

use nostyra_core_kit::state_codec::{StateCodec, StateItem};

use super::super::bus::{Bus, Devices};
use super::super::core::Core;
use super::Translator;

#[link(wasm_import_module = "test")]
unsafe extern "C" {
    fn say(text: *const u8, bytes: usize);
}

fn tell(text: &str) {
    // SAFETY: the host only reads the text.
    unsafe { say(text.as_ptr(), text.len()) };
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u16 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u16
    }

    fn below(&mut self, end: u16) -> u16 {
        self.next() % end
    }
}

/// Words of an instruction that stands at `at`.
fn instruction(random: &mut Random, at: u16) -> Vec<u16> {
    let near = at + random.below(24);
    let low = random.below(32);
    // Not the product's parts, and seldom the stacks.
    let register = match random.below(32) {
        12..=15 if random.below(4) != 0 => 26,
        register => register,
    };
    match random.below(40) {
        0 => vec![0x0004 + random.below(28)],
        1 => vec![0x0080 | register, random.next()],
        2 => vec![0x0098 | register & 7, random.next()],
        3 => vec![0x0080 | register & 7, random.below(0x1100)],
        4 => vec![0x00C0 | random.below(64), random.below(0x1900)],
        5 => vec![
            0x0200 | random.below(2) << 8 | random.below(7) << 5,
            random.next(),
        ],
        6 => vec![0x0210 | random.below(2) << 8 | random.below(16)],
        7 => vec![0x0400 | random.below(0x0C00)],
        8 => vec![0x0270 | random.below(16)],
        9 => vec![0x0290 | random.below(16), near],
        10 => vec![0x02B0 | random.below(16), near],
        11 => vec![0x02D0 | random.below(16)],
        12 => vec![0x1100 | random.below(5), near],
        13 => vec![0x0060 | register & 0x1B, near],
        14 => vec![0x1000 | random.below(9)],
        15 => vec![0x1200 | random.below(2) << 8 | random.below(8)],
        16 => vec![0x1400 | random.below(0x200)],
        17..=19 => vec![0x1800 | random.below(0x400) & !31 | register],
        20 => vec![0x1C00 | low << 5 | register],
        21 => vec![0x2000 | random.below(0x1000)],
        22 => vec![0x8000 | random.below(16) << 8 | random.below(256)],
        // An accelerator register, or the copy.
        23 if random.below(4) == 0 => vec![0x1600 | 0xA0 + random.below(0x60), random.next()],
        24..=26 => vec![0x3000 | random.below(0x1000)],
        _ => vec![0x4000 + random.below(0xC000)],
    }
}

struct Machine {
    core: Core,
    devices: Devices,
    ram: Vec<u8>,
    aram: Vec<u8>,
}

impl Machine {
    fn new(seed: u64, length: usize) -> Self {
        let mut random = Random(seed * 2 + 1);
        for _ in 0..8 {
            random.next();
        }
        let mut core = Core::default();
        let mut at = 0;
        while at < length {
            for word in instruction(&mut random, at as u16) {
                core.program[at] = word;
                at += 1;
            }
        }
        // Around again.
        core.program[at..at + 2].copy_from_slice(&[0x029F, 0]);
        core.reset(0);
        core.halted = false;
        for word in core.data.iter_mut() {
            *word = random.next();
        }
        core.ar = std::array::from_fn(|_| random.below(0x1800));
        core.ix = std::array::from_fn(|_| random.below(9).wrapping_sub(4));
        let rings = [0xFFFF, 0xFFFF, 159, 0, 1, 7, 100];
        core.wr = std::array::from_fn(|_| rings[random.below(7) as usize]);
        core.page = random.below(2);
        core.modes = random.next() & 0xE0C0;
        let mut devices = Devices::default();
        for at in 0xFFA0..0xFFB0 {
            devices.accelerator.set_register(at, random.next());
        }
        let bytes = |random: &mut Random| (0..0x1000).map(|_| random.next() as u8).collect();
        Self {
            core,
            devices,
            ram: bytes(&mut random),
            aram: bytes(&mut random),
        }
    }

    /// Runs, and gives everything that a state would have.
    fn run(&mut self, translator: Option<&mut Translator>, cycles: i64) -> (i64, Vec<u8>) {
        let mut bus = Bus {
            ram: &mut self.ram,
            aram: &mut self.aram,
            devices: &mut self.devices,
        };
        let core = &mut self.core;
        let over = match translator {
            Some(translator) => translator.run(core, &mut bus, cycles),
            None => core.run(&mut bus, cycles),
        };
        let mut state = vec![0; 0x5000];
        let new_program = core.new_program;
        let mut codec = StateCodec::save(&mut state, 0, 0);
        core.sync(&mut codec);
        self.devices.sync(&mut codec);
        core.new_program = new_program;
        state.extend_from_slice(&self.ram);
        (over, state)
    }
}

/// The first run whose end differs, if there is one.
fn compare(seed: u64, length: usize) -> Option<String> {
    let (mut slow, mut fast) = (Machine::new(seed, length), Machine::new(seed, length));
    let mut translator = Translator::new()?;
    translator.patience = (seed % 4) as u8;
    let mut random = Random(seed + 99);
    for run in 0..20 {
        let cycles = i64::from(1 + random.below(400));
        let from = slow.core.pc;
        let (a, b) = (
            slow.run(None, cycles),
            fast.run(Some(&mut translator), cycles),
        );
        if a == b {
            continue;
        }
        let (x, y) = (&slow.core, &fast.core);
        let mut found = format!(
            "run {run} of {cycles} from {from:04X}: over {} {}",
            a.0, b.0
        );
        let mut number = |name: &str, a: i64, b: i64| {
            if a != b {
                found += &format!(", {name} {a:X} {b:X}");
            }
        };
        number("pc", x.pc.into(), y.pc.into());
        for i in 0..4 {
            number(&format!("ar{i}"), x.ar[i].into(), y.ar[i].into());
            number(&format!("ix{i}"), x.ix[i].into(), y.ix[i].into());
            number(&format!("wr{i}"), x.wr[i].into(), y.wr[i].into());
        }
        for i in 0..2 {
            number(&format!("ac{i}"), x.ac[i], y.ac[i]);
            number(&format!("axl{i}"), x.ax_low[i].into(), y.ax_low[i].into());
            number(&format!("axh{i}"), x.ax_high[i].into(), y.ax_high[i].into());
        }
        number("product", x.product, y.product);
        number("m2", x.product_m2.into(), y.product_m2.into());
        number("page", x.page.into(), y.page.into());
        number("modes", x.modes.into(), y.modes.into());
        number("result", x.result, y.result);
        number("wide", x.result_wide, y.result_wide);
        number("carry", x.carry.into(), y.carry.into());
        number("overflow", x.overflow.into(), y.overflow.into());
        number("changes", x.changes as i64, y.changes as i64);
        number("pending", x.pending.into(), y.pending.into());
        for (name, a, b) in [
            ("calls", &x.calls, &y.calls),
            ("values", &x.values, &y.values),
            ("ends", &x.loop_ends, &y.loop_ends),
            ("counts", &x.loop_counts, &y.loop_counts),
        ] {
            number(name, a.depth.into(), b.depth.into());
            number(name, a.top().into(), b.top().into());
        }
        if let Some(at) = x.data.iter().zip(y.data.iter()).position(|(a, b)| a != b) {
            number(
                &format!("data {at:X}"),
                x.data[at].into(),
                y.data[at].into(),
            );
        }
        return Some(found);
    }
    None
}

#[test]
fn translated_programs_do_what_the_interpreter_does() {
    std::panic::set_hook(Box::new(|info| tell(&info.to_string())));
    let mut wrong = 0;
    for seed in 0..3000 {
        // Short programs find mistakes that are easy to read.
        let length = 2 + seed as usize / 60;
        if let Some(found) = compare(seed, length) {
            wrong += 1;
            let program = Machine::new(seed, length).core.program;
            let words: Vec<_> = program[..length + 3]
                .iter()
                .map(|w| format!("{w:04X}"))
                .collect();
            tell(&format!("seed {seed}: {found}\n  {}", words.join(" ")));
            if wrong == 6 {
                break;
            }
        }
    }
    assert_eq!(wrong, 0, "programs differ");
}
