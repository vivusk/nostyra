//! Programs of the vector units.

use super::processor::Random;
use crate::jit::units::Units;
use crate::vu::Vu;

const END: u32 = 1 << 30;
const NOP: u32 = 0x2FF;
/// A lower instruction that does nothing.
const IDLE: u32 = 0x8000_0000 | 0x33C;

fn group(number: u32) -> u32 {
    if number < 60 {
        number
    } else {
        60 | number & 3 | ((number - 64) >> 2) << 6
    }
}

/// Registers mostly from a few, so that pairs wait for each other.
fn register(random: &mut Random) -> u32 {
    if random.below(4) == 0 {
        random.below(32)
    } else {
        random.below(5)
    }
}

fn fields(random: &mut Random) -> u32 {
    [15, 14, 15, 8, 1, 2, random.next() as u32 & 15][random.below(7) as usize] << 21
}

fn upper(random: &mut Random) -> u32 {
    let registers = register(random) << 16 | register(random) << 11;
    match random.below(10) {
        0 | 1 => NOP,
        // clip
        2 => 14 << 21 | registers | group(95),
        3..=6 => fields(random) | registers | register(random) << 6 | random.below(48),
        _ => {
            let number = 64 + random.below(47);
            if number == 95 || number == 111 {
                return NOP;
            }
            fields(random) | registers | group(number)
        }
    }
}

fn lower(random: &mut Random) -> u32 {
    let (s, t) = (register(random), register(random));
    let (is, it, id) = (random.below(6), random.below(6), random.below(6));
    let near = random.next() as u32 & 0x7FF;
    let any = random.next() as u32;
    let with = |random: &mut Random, kind: u32| kind << 25 | fields(random);
    match random.below(24) {
        0 | 1 => IDLE,
        2 | 3 => with(random, 0) | t << 16 | is << 11 | near,
        4 | 5 => with(random, 1) | it << 16 | s << 11 | near,
        6 => with(random, 4) | it << 16 | is << 11 | near,
        7 => with(random, 5) | it << 16 | is << 11 | near,
        8 => (8 + random.below(2)) << 25 | (any & 15) << 21 | it << 16 | is << 11 | near,
        9 => {
            let kind = [0x10, 0x11, 0x12, 0x13, 0x1C][random.below(5) as usize];
            kind << 25 | any & 0xFF_FFFF
        }
        10 => {
            let kind = [0x14, 0x15, 0x16, 0x17][random.below(4) as usize];
            kind << 25 | (any >> 31) << 21 | it << 16 | near
        }
        11 => [0x18, 0x1A, 0x1B][random.below(3) as usize] << 25 | it << 16 | is << 11,
        12 | 13 => {
            let number = [48, 49, 50, 52, 53][random.below(5) as usize];
            0x40 << 25 | it << 16 | is << 11 | id << 6 | group(number)
        }
        14 => {
            let number = [112, 113][random.below(2) as usize];
            with(random, 0x40) | t << 16 | s << 11 | group(number)
        }
        15 | 16 => {
            let number = [116, 118, 125][random.below(3) as usize];
            with(random, 0x40) | t << 16 | is << 11 | group(number)
        }
        17 => {
            let number = [117, 119][random.below(2) as usize];
            with(random, 0x40) | it << 16 | s << 11 | group(number)
        }
        18 | 19 => {
            let number = [120, 121, 122, 123][random.below(4) as usize];
            0x40 << 25 | (any & 15) << 21 | t << 16 | s << 11 | group(number)
        }
        20 => {
            let number = [124, 130, 131][random.below(3) as usize];
            0x40 << 25 | (any & 3) << 21 | it << 16 | s << 11 | group(number)
        }
        21 => {
            let number = [128, 129, 164, 126, 127][random.below(5) as usize];
            let (s, t) = if !(127..164).contains(&number) {
                (is, it)
            } else {
                (is, t)
            };
            with(random, 0x40) | t << 16 | s << 11 | group(number)
        }
        22 => {
            let number = [168, 169, 172][random.below(3) as usize];
            0x40 << 25 | it << 16 | is << 11 | group(number)
        }
        _ => {
            let list = [
                176, 177, 178, 179, 180, 181, 182, 184, 185, 186, 187, 187, 188, 189, 190,
            ];
            let number = list[random.below(list.len() as u32) as usize];
            0x40 << 25 | (any & 3) << 21 | s << 11 | group(number)
        }
    }
}

fn branch(random: &mut Random, back: bool, at: u32) -> u32 {
    let (is, it) = (random.below(6), random.below(6));
    let distance = if back {
        // A loop, which chance or a full counter ends.
        (1 + random.below(at.min(12))).wrapping_neg() & 0x7FF
    } else {
        1 + random.below(8)
    };
    let kinds = [0x20, 0x21, 0x28, 0x29, 0x2C, 0x2D, 0x2E, 0x2F];
    let kind = kinds[(random.below(8) as usize).max(if back { 2 } else { 0 })];
    kind << 25 | it << 16 | is << 11 | distance
}

/// Pairs of a program that surely ends: the memory behind it is all ends.
fn program(random: &mut Random) -> Vec<[u32; 2]> {
    let length = 4 + random.below(90);
    let mut pairs: Vec<[u32; 2]> = Vec::new();
    // Some programs do not look at flags.
    let blind = random.below(2) == 0;
    for at in 0..length {
        let mut up = upper(random);
        let mut low = lower(random);
        if blind && matches!(low >> 25, 0x14..=0x1B) {
            low = IDLE;
        }
        if random.below(8) == 0 {
            let back = at > 2 && random.below(3) == 0;
            low = branch(random, back, at);
        } else if random.below(12) == 0 {
            up |= 1 << 31;
            low = random.word();
        }
        if random.below(40) == 0 {
            up |= END;
        }
        // Some jumps by register, to where 15 points: behind the program.
        if random.below(60) == 0 {
            low = 0x24 << 25 | 15 << 11;
        }
        pairs.push([low, up & !(1 << 31) | up & 1 << 31]);
    }
    pairs
}

fn unit(random: &mut Random, pairs: &[[u32; 2]], bytes: usize) -> Vu {
    let mut vu = Vu::new(bytes);
    let mut code: Vec<u8> = Vec::new();
    for at in 0..bytes / 8 {
        let pair = pairs.get(at).copied().unwrap_or([IDLE, NOP | END]);
        code.extend(pair.iter().flat_map(|word| word.to_le_bytes()));
    }
    vu.write_code(0, &code);
    for bytes in vu.data.as_chunks_mut::<4>().0 {
        bytes.copy_from_slice(&random.word().to_le_bytes());
    }
    for i in 1..32 {
        vu.reg.vf[i] = random.quad().words();
    }
    for i in 1..15 {
        vu.reg.vi[i] = random.word() & 0xFFFF;
    }
    vu.reg.vi[15] = pairs.len() as u32 + 1;
    vu.reg.acc = random.quad().words();
    (vu.reg.q, vu.reg.i, vu.reg.p) = (random.word(), random.word(), random.word());
    vu.reg.clip = random.word() & 0xFF_FFFF;
    vu.reg.status = random.word() & 0xFFF;
    vu.reg.mac = random.word() & 0xFF;
    vu.reg.r = 0x3F80_0000 | random.word() & 0x7F_FFFF;
    (vu.top, vu.itop) = (random.below(1024), random.below(1024));
    vu
}

fn compare(units: &mut Units, seed: u64, pairs: &[[u32; 2]]) -> Option<String> {
    let number = (seed & 1) as usize;
    let bytes = [4 << 10, 16 << 10][number];
    let mut random = Random(seed);
    let mut a = unit(&mut random, pairs, bytes);
    let mut random = Random(seed);
    let mut b = unit(&mut random, pairs, bytes);
    units.contents = [None; 2];
    // The second time the blocks exist already.
    for start in [0, 0, 1] {
        let (mut kicks_a, mut kicks_b) = (Vec::new(), Vec::new());
        let cycles_a = a.run(start, &mut |_, (at, _)| kicks_a.push(at));
        let cycles_b = units.run(number, &mut b, start, &mut |_, at| kicks_b.push(at));
        for i in 0..32 {
            if a.reg.vf[i] != b.reg.vf[i] {
                let (a, b) = (a.reg.vf[i], b.reg.vf[i]);
                return Some(format!("vf{i}: {a:08X?} {b:08X?}"));
            }
        }
        if a.reg != b.reg {
            let show = |vu: &Vu| {
                let r = &vu.reg;
                format!(
                    "acc {:X?} vi {:X?} q {:X} p {:X} i {:X} r {:X} mac {:X} status {:X} clip {:X} pc {:X}",
                    r.acc, r.vi, r.q, r.p, r.i, r.r, r.mac, r.status, r.clip, r.pc
                )
            };
            return Some(format!("{}\n{}", show(&a), show(&b)));
        }
        if cycles_a != cycles_b {
            return Some(format!("cycles {cycles_a} {cycles_b}"));
        }
        if a.data != b.data || kicks_a != kicks_b {
            return Some("data or kicks".to_string());
        }
    }
    None
}

#[test]
fn random_programs_do_the_same() {
    let seeds: Vec<u64> = (1..=6000).collect();
    let failures: Vec<String> = std::thread::scope(|scope| {
        let parts = seeds.chunks(seeds.len() / 4).map(|seeds| {
            scope.spawn(move || {
                let mut units = Units::new().expect("memory for code");
                let found = seeds
                    .iter()
                    .find_map(|&seed| check(&mut units, seed * 0x9E37_79B9_7F4A_7C15));
                assert!(units.work.instructions > 1000);
                found
            })
        });
        let parts: Vec<_> = parts.collect();
        parts
            .into_iter()
            .filter_map(|part| part.join().unwrap())
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn check(units: &mut Units, seed: u64) -> Option<String> {
    let mut random = Random(seed);
    let mut pairs = program(&mut random);
    compare(units, seed, &pairs)?;
    for i in 0..pairs.len() {
        for (half, nothing) in [(0, IDLE), (1, NOP)] {
            let kept = pairs[i];
            pairs[i][half] = nothing;
            if half == 1 && kept[1] >> 31 != 0 {
                pairs[i][0] = IDLE;
            }
            if compare(units, seed, &pairs).is_none() {
                pairs[i] = kept;
            }
        }
    }
    let what = compare(units, seed, &pairs)?;
    let list: Vec<String> = pairs
        .iter()
        .enumerate()
        .filter(|(_, pair)| **pair != [IDLE, NOP])
        .map(|(i, [low, up])| {
            use crate::vu::pair::Word;
            let (l, u) = (Word(*low), Word(*up));
            format!(
                "{i}: upper {up:08X} number {} f{:X} t{} s{} d{}; lower {low:08X} kind {:X} number {} f{:X} t{} s{} near {}",
                u.number(), u.fields(), u.ft(), u.fs(), u.fd(),
                low >> 25, l.number(), l.fields(), l.ft(), l.fs(), l.near() as i32
            )
        })
        .collect();
    Some(format!("seed {seed:X}\n{}\n{what}", list.join("\n")))
}

/// A branch right behind the pair that wrote its register goes by the old value; if it had
/// to wait for something else meanwhile, by the new one.
#[test]
fn a_branch_that_waits_sees_the_new_value() {
    // iaddiu vi1,vi0,1
    let write = 0x08 << 25 | 1 << 16 | 1;
    // ilw.x vi2,0(vi0): four cycles until it can be used.
    let load = 0x04 << 25 | 8 << 21 | 2 << 16;
    // ibne vi1,vi2,+3; the data are zero.
    let branch = 0x29 << 25 | 2 << 16 | 1 << 11 | 3;
    // iaddiu vi3,vi0,7: only without the branch.
    let passed = 0x08 << 25 | 3 << 16 | 7;
    for (first, expected) in [(IDLE, 7), (load, 0)] {
        let pairs = [first, write, branch, IDLE, passed, IDLE].map(|low| [low, NOP]);
        let new = || {
            let mut vu = unit(&mut Random(5), &pairs, 4 << 10);
            vu.data.fill(0);
            vu.reg.vi[1..4].fill(0);
            vu
        };
        let mut units = Units::new().expect("memory for code");
        let (mut a, mut b) = (new(), new());
        a.run(0, &mut |_, _| ());
        units.run(0, &mut b, 0, &mut |_, _| ());
        assert!(units.work.instructions > 0);
        assert_eq!((a.reg.vi[3], b.reg.vi[3]), (expected, expected));
    }
}
