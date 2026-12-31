//! What is said about many rounds at once has to be true for each of them.

use super::*;
use crate::memory::MemoryBox;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }

    /// Mostly numbers near those where something changes.
    fn number(&mut self) -> u32 {
        let near = [0, 0x7F, 0xFF, 0x7FFF, 0xFFFF, 1 << 31, 100, self.next()];
        near[self.below(8) as usize]
            .wrapping_add(self.below(5))
            .wrapping_sub(2)
    }

    fn what(&mut self) -> What {
        match self.below(6) {
            0 | 1 => FIXED,
            2 => What::Step(self.below(9).wrapping_sub(4)),
            3 => What::Bits(1 << self.below(32) | 1 << self.below(32)),
            _ => {
                let (a, b) = (self.number(), self.number());
                What::Range(a.min(b), a.max(b))
            }
        }
    }

    /// One that fits, often the first or the last one.
    fn sample(&mut self, value: u32, what: What, round: u32) -> u32 {
        match what {
            What::Step(step) => value.wrapping_add(step.wrapping_mul(round)),
            What::Bits(unknown) => value & !unknown | self.next() & unknown,
            What::Range(low, high) => match self.below(4) {
                0 => low,
                1 => high,
                _ => low + (u64::from(self.next()) % (u64::from(high - low) + 1)) as u32,
            },
        }
    }
}

const ROUNDS: u64 = 50;

fn fits(value: u32, first: u32, what: What, round: u32) -> bool {
    match what {
        What::Step(step) => value == first.wrapping_add(step.wrapping_mul(round)),
        What::Bits(unknown) => (value ^ first) & !unknown == 0,
        What::Range(low, high) => (low..=high).contains(&value),
    }
}

#[test]
fn every_round_is_as_the_walk_says() {
    let mut memory = MemoryBox::new();
    let mut bus = Bus::new();
    let mut random = Random(0x1234_5678_9ABC);
    let start = Start {
        from: 100,
        target: 90,
        time: 0,
    };
    let assumed = Assumed {
        steps: [0; VALUES],
        cells: Vec::new(),
        rounds: ROUNDS,
        period: 100,
    };
    let mut kinds = [0; 256];
    for _ in 0..if cfg!(debug_assertions) {
        150_000
    } else {
        1_500_000
    } {
        let op = decode(random.next() as u16, 0);
        if registers(op).is_none() || op.kind() == k::Stc && op.m() != 0 {
            continue;
        }
        let mut walk = Walk::new(&Cpu::new(), 0, &start, &assumed);
        for i in 0..T {
            walk.set(i, random.number(), random.what());
        }
        let is_bit = random.below(2) != 0;
        walk.set(T, random.below(2), if is_bit { BIT } else { FIXED });
        walk.cpu.sr |= random.next() & FLAGS;
        walk.knows_flags = random.below(2) != 0;
        let before = walk.clone();
        let mut world = World {
            memory: memory.parts(),
            bus: &mut bus,
            assumed: &assumed,
            now: 0,
        };
        assert!(walk.instruction(op, 0, &mut world) == Ok(()));
        for _ in 0..4 {
            let round =
                [0, random.below(ROUNDS as u32 + 1), ROUNDS as u32][random.below(3) as usize];
            let mut cpu = before.cpu.clone();
            for i in 0..T {
                let value = random.sample(before.value(i), before.what[i], round);
                if let Some(register) = value_mut(&mut cpu, i) {
                    *register = value;
                }
            }
            let mut t = random.sample(before.cpu.t, before.what[T], round);
            if !before.knows_flags {
                cpu.sr = cpu.sr & !FLAGS | random.next() & FLAGS;
            }
            plain::run::<false>(
                op,
                0,
                &mut cpu,
                &mut t,
                &mut memory.parts(),
                &mut bus,
                |_| 0,
            );
            for (i, value) in values(&cpu, t).into_iter().enumerate() {
                assert!(
                    fits(value, walk.value(i), walk.what[i], round),
                    "{op:x?} value {i}: {value:X} is not {:X} {:X?} in round {round}, from n {:X} {:X?} m {:X} {:X?}",
                    walk.value(i),
                    walk.what[i],
                    before.value(op.n()),
                    before.what[op.n()],
                    before.value(op.m()),
                    before.what[op.m()],
                );
            }
            assert!(
                !walk.knows_flags || (cpu.sr ^ walk.cpu.sr) & FLAGS == 0,
                "{op:x?}"
            );
        }
        kinds[usize::from(op.kind())] += 1;
    }
    assert!(kinds.iter().filter(|&&count| count > 0).count() > 50);
}

#[test]
fn divisions_are_as_the_walk_says() {
    let mut random = Random(0x0009_8765_4321);
    let start = Start {
        from: 100,
        target: 90,
        time: 0,
    };
    let assumed = Assumed {
        steps: [0; VALUES],
        cells: Vec::new(),
        rounds: ROUNDS,
        period: 100,
    };
    let op = Op::new(k::Divide, 2, 0, 1 | 32 << 4);
    for _ in 0..100_000 {
        let mut walk = Walk::new(&Cpu::new(), 0, &start, &assumed);
        walk.set(0, random.number().max(1), FIXED);
        let (a, b) = (random.number(), random.number());
        walk.set(1, a, What::Range(a.min(b), a.max(b)));
        let before = walk.clone();
        assert!(walk.divide(op) == Ok(()));
        for _ in 0..3 {
            let mut cpu = before.cpu.clone();
            cpu.r[1] = random.sample(before.value(1), before.what[1], 0);
            let (number, divisor) = (cpu.r[1], cpu.r[0]);
            let t = cpu.divide(2, 0, 1, 32, 0);
            assert!(
                fits(cpu.r[1], walk.value(1), walk.what[1], 0),
                "{number:X} / {divisor:X}"
            );
            if let Some((2, remainders)) = walk.remainder {
                let what = remainders[t as usize];
                assert!(
                    fits(cpu.r[2], 0, what, 0),
                    "{number:X} / {divisor:X}: {what:X?}"
                );
            } else {
                assert!(divisor > 1 << 31 || before.what[1] == FIXED);
            }
        }
    }
}
