//! States have to go on exactly as the console did, and damaged ones must do no harm.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::cdrom_tests::Bench;
use crate::console::Console;
use crate::save_state::VERSION;
use crate::sound_tests::{flat_block, prepare, write, HALL};
use crate::test_programs::{console_with_discs, for_each_seed, noisy_console, state, stir, Random};

/// What each version saves. Only add rows: a changed one means that states made by a release
/// can no longer be read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [u64; VERSION as usize] = [0xBD38_22F7_2420_B271];

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            Console::new(false).sync_state(&mut codec, 0);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

#[test]
fn states_of_newer_cores_are_refused() {
    let mut console = Console::new(false);
    let mut saved = state(&mut console);
    for version in [0, VERSION + 1, u32::MAX] {
        saved[8..12].copy_from_slice(&version.to_le_bytes());
        assert!(!console.load_state(&saved));
    }
}

fn fixture(version: u32) -> std::path::PathBuf {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/states/nostyra_psx"
    );
    std::path::Path::new(folder).join(format!("v{version}.state.gz"))
}

const COUNT: u32 = 0x8002_0000;
/// Fills the screen with one color after the other, and counts.
const COLORS: [u32; 16] = [
    0x3C08_1F80, // lui t0, 0x1F80
    0x3C0A_0200, // lui t2, 0x0200
    0x3C0B_00F0, // lui t3, 0x00F0
    0x356B_0140, // ori t3, 0x0140
    0x3C0C_8002, // lui t4, 0x8002
    0x2529_0123, // addiu t1, 0x0123
    0xAD8D_0000, // sw t5, 0(t4)
    0x012A_7025, // or t6, t1, t2
    0xAD0E_1810, // sw t6, 0x1810(t0)
    0xAD00_1810, // sw zero, 0x1810(t0)
    0xAD0B_1810, // sw t3, 0x1810(t0)
    0x240F_7000, // addiu t7, zero, 0x7000
    0x15E0_FFFF, // bne t7, zero, -1
    0x25EF_FFFF, // addiu t7, -1
    0x1000_FFF6, // b -10
    0x25AD_0001, // addiu t5, 1
];

/// What a state and the sound come to, ten frames after the file of each version was loaded.
/// Another number means that the emulation does something else than before: change it only if
/// that was the aim. The files themselves never change.
const AFTERWARDS: [u64; VERSION as usize] = [0xE8C9_8E9E_43C9_9759];

/// What fills part of each large block. No two of them are alike.
fn mark(block: u32, i: usize) -> u16 {
    (i as u16 + 1).wrapping_mul(0x9E37) ^ (block as u16 + 1).wrapping_mul(0x2F1B)
}
const MARKS: usize = 0x100;
/// Where there is nothing else, in halfwords.
const MARKED_RAM: usize = 0x8_0000;
const MARKED_VRAM: usize = 1024 * 400 + 512;
const MARKED_SOUND_RAM: usize = 0x2_0000;
const MARKED_CARD: usize = 0x1000;
/// Registers that the program leaves alone.
const MARKED_REGISTERS: std::ops::Range<usize> = 16..32;

fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

fn bytes(item: &mut impl StateItem) -> Vec<u8> {
    let mut size = StateCodec::measure(0, VERSION);
    size.item(item);
    let mut bytes = vec![0; size.position()];
    StateCodec::save(&mut bytes, 0, VERSION).item(item);
    bytes
}

/// Everything but the large blocks, by its name.
fn parts(console: &mut Console) -> [(&'static str, Vec<u8>); 15] {
    let [first, second] = &mut console.ports;
    [
        ("processor", bytes(&mut console.cpu)),
        ("cache", bytes(&mut console.code.tags)),
        ("GTE", bytes(&mut console.gte)),
        ("interrupts", bytes(&mut console.interrupts)),
        ("timers", bytes(&mut console.timers)),
        ("DMA", bytes(&mut console.dma)),
        ("GPU", bytes(&mut console.gpu)),
        ("SPU", bytes(&mut console.spu)),
        ("MDEC", bytes(&mut console.mdec)),
        ("drive", bytes(&mut console.cdrom)),
        ("serial port", bytes(&mut console.serial)),
        ("pads 1", bytes(&mut first.pads)),
        ("pads 2", bytes(&mut second.pads)),
        ("card 1", bytes(&mut first.card)),
        ("card 2", bytes(&mut second.card)),
    ]
}

/// Real files, written by each version with every part of the console at work.
#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = console_with_discs(false);
        let fresh = parts(&mut console);
        assert!(console.load_state(&saved), "version {version}");
        assert_eq!(console.discs.index(), 1);
        if version == VERSION {
            assert!(state(&mut console) == saved, "something was changed");
        }

        for ((name, now), (_, fresh)) in parts(&mut console).into_iter().zip(fresh) {
            assert!(now != fresh, "version {version}: {name} is as at power-on");
        }
        for i in 0..MARKS {
            let halfword = |bytes: &[u8]| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
            let found = [
                halfword(&console.memory.ram[2 * MARKED_RAM..]),
                halfword(&console.memory.scratchpad),
                console.gpu.vram[MARKED_VRAM + i],
                console.spu.ram[MARKED_SOUND_RAM + i],
                halfword(&console.ports[0].card.data[2 * MARKED_CARD..]),
                halfword(&console.ports[1].card.data[2 * MARKED_CARD..]),
            ];
            let marks = [0, 1, 2, 3, 4, 5].map(|block| mark(block, i));
            assert_eq!(found, marks, "version {version}, {i}");
        }
        for n in MARKED_REGISTERS {
            assert_eq!(console.cpu.r[n], u32::from(mark(6, n)) << 8, "register {n}");
        }
        // The sector that came last waits to be heard.
        let sector = console.discs.sector(console.cdrom.passed).to_vec();
        let song: Vec<u16> = sector.as_chunks().0[..64]
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        let waiting = console.spu.cd.waiting();
        assert!(waiting.windows(64).any(|part| part == song), "no song");

        console.audio.clear();
        let count = console.memory.word(COUNT);
        let mut colors = std::collections::HashSet::new();
        for _ in 0..10 {
            console.run_frame();
            colors.insert(console.vram()[0]);
        }
        assert!(
            console.memory.word(COUNT) > count,
            "version {version} stands still"
        );
        assert!(colors.len() > 1, "version {version} draws nothing");
        let [left, right] = [0, 1].map(|side| {
            let samples = console.audio.iter().skip(side).step_by(2);
            samples.map(|sample| sample.unsigned_abs()).max()
        });
        // The song is on both sides, the voice only on the left.
        assert!(right > Some(1000), "version {version} lost its song");
        assert!(left > right, "version {version} lost its voice");
        // Without the version, which is the present one now.
        let sound = std::mem::take(&mut console.audio);
        let sound = sound.into_iter().flat_map(i16::to_le_bytes);
        let after = hash(state(&mut console).drain(16..).chain(sound));
        let wanted = AFTERWARDS[version as usize - 1];
        assert!(after == wanted, "version {version}: now {after:#X}");
    }
}

/// Gives every part something to do that takes longer than until the next instruction.
fn use_every_part(console: &mut Console) {
    let [first, second] = &mut console.ports;
    let blocks: [&mut [u8]; 4] = [
        &mut console.memory.ram[2 * MARKED_RAM..],
        &mut console.memory.scratchpad,
        &mut first.card.data[2 * MARKED_CARD..],
        &mut second.card.data[2 * MARKED_CARD..],
    ];
    for (block, target) in [0, 1, 4, 5].into_iter().zip(blocks) {
        for (i, pair) in target.as_chunks_mut().0[..MARKS].iter_mut().enumerate() {
            *pair = mark(block, i).to_le_bytes();
        }
    }
    for i in 0..MARKS {
        console.gpu.vram[MARKED_VRAM + i] = mark(2, i);
        console.spu.ram[MARKED_SOUND_RAM + i] = mark(3, i);
    }
    for n in MARKED_REGISTERS {
        console.cpu.r[n] = u32::from(mark(6, n)) << 8;
    }

    for register in 0..64 {
        let value = u32::from(mark(7, register)) << 16 | u32::from(mark(8, register));
        console.gte.write(register as u8, value);
    }
    // A point is turned and moved.
    console.gte.run(0x4A18_0001);

    let now = console.clock;
    let mut write_io = |address: u32, value: u32| {
        console.write_io(0x1F80_1000 + address, value, 4, now);
    };
    // Interrupts, which the processor does not take.
    write_io(0x074, 0x7FF);
    // Timers: with the picture, up to a target, and slowly.
    for (timer, target, mode) in [(0, 0x1234, 0x151), (1, 0x80, 0x158), (2, 0x4321, 0x258)] {
        write_io(0x108 + 0x10 * timer, target);
        write_io(0x104 + 0x10 * timer, mode);
    }
    // Tables for videos, and the start of a picture.
    write_io(0x824, 0x6000_0000);
    write_io(0x820, 0x6000_0000);
    (0..32).for_each(|i| write_io(0x820, 0x0102_0304 * (i % 8 + 1)));
    write_io(0x820, 0x4000_0001);
    (0..32).for_each(|i| write_io(0x820, 0x0203_0102 + i));
    write_io(0x820, 0x3000_0100);
    for word in [0x0123_0455, 0xFE00_0402, 0x0201_0833, 0xFE00_FE00] {
        write_io(0x820, word);
    }
    // Transfers that wait for their device, and an interrupt at the end of each.
    write_io(0x0F0, 0x0888_8888);
    write_io(0x0F4, 0x00FF_0000);
    for (channel, base, count, control) in [
        (1, 0x3_0000, 0x4_0020, 0x0100_0200),
        (3, 0x3_8000, 0x1_0200, 0x1100_0000),
        (4, 0x4_0000, 0x8_0010, 0x0100_0201),
    ] {
        write_io(0x080 + 0x10 * channel, base);
        write_io(0x084 + 0x10 * channel, count);
        write_io(0x088 + 0x10 * channel, control);
    }
    // A texture with a palette, and a command that is not complete yet.
    console.write_gpu([0xE200_0C63, 0xE500_1002], now);
    console.write_gpu([0x6580_8080, 0x0110_0008, 0x4000_0100, 0x0010_0010], now);
    console.write_gpu([0x0212_3456], now);

    // Noise, a volume that falls, reverb, and data that waits for the transfer to start.
    for (register, value) in (0..).zip(HALL) {
        write(console, 0x1C0 + 2 * register, value);
    }
    write(console, 0x1A2, ((0x8_0000 - 0xADE0) / 8) as u16);
    prepare(console, 2, 0x2000);
    for (register, value) in [
        (0x184, 0x1000),
        (0x186, 0x1000),
        (0x020, 0x0800),
        (0x022, 0),
        (0x198, 1),
        (0x194, 4),
        (0x188, 4),
        (0x1AA, 0xC081),
        (0x010, 0xE050),
        (0x1A6, 0x7000),
        (0x1A8, 0x1111),
        (0x1A8, 0x2222),
    ] {
        write(console, register, value);
    }

    // The game turns the sticks on and starts the motors; then it looks at the buttons.
    console.ports[0].pads[0].buttons = 0xBFEF;
    console.ports[0].pads[0].sticks = [0x12, 0x34, 0x56, 0x78];
    console.ports[1].pads[0].buttons = 0xFFF7;
    for sent in [
        &[1, 0x43, 0, 1][..],
        &[1, 0x44, 0, 1, 3],
        &[1, 0x4D, 0, 0, 1],
        &[1, 0x43, 0, 0],
        &[1, 0x42, 0, 1, 0x90],
    ] {
        console.ports[0].rest();
        for i in 0..9 {
            console.ports[0].exchange(sent.get(i).copied().unwrap_or(0));
        }
    }
    // The second controller is still being set up.
    console.ports[1].pads[0].sticks = [0x9A, 0xBC, 0xDE, 0xF0];
    for sent in [1, 0x43, 0, 1, 0] {
        console.ports[1].exchange(sent);
    }
    console.ports[1].rest();
    for sent in [1, 0x4C, 0, 1] {
        console.ports[1].exchange(sent);
    }
    console.write_io(0x1F80_1048, 0x0D, 2, now);
    console.write_io(0x1F80_104E, 0x88, 2, now);
    console.write_io(0x1F80_104A, 0x1003, 2, now);
    for sent in [1, 0x42, 0] {
        console.ports[0].exchange(sent);
    }
    console.write_io(0x1F80_1040, 1, 1, now);
    console.write_io(0x1F80_1040, 0x42, 1, now);
    // A sector on its way to each card.
    console.ports[1].card.start();
    for sent in [0x57, 0, 0, 0, 0x55, 0xA1, 0xA2, 0xA3, 0xA4] {
        console.ports[1].card.exchange(sent);
    }
    console.ports[0].card.start();
    for sent in [0x52, 0, 0, 1, 0x23, 0, 0, 0, 0, 0] {
        console.ports[0].card.exchange(sent);
    }
    // Parameters without a command.
    for value in [0x12, 0x34] {
        console.write_io(0x1F80_1802, value, 1, now);
    }
    console.schedule();
}

/// Run once for a new version: `cargo test -p nostyra-psx write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut bench = Bench::new();
    let console = &mut bench.console;
    assert!(console.discs.select(1));
    for (i, &opcode) in COLORS.iter().enumerate() {
        console.poke32(0x8001_0000 + 4 * i as u32, opcode);
    }
    console.write_cop0(12, 0);
    console.cpu.pc = 0x8001_0000;
    let now = console.clock;
    console.write_gpu([0xE300_0000, 0xE407_FFFF], now);
    // A square wave that goes on forever, on the left.
    flat_block(console, 0x2000, 4, 0, 5);
    flat_block(console, 0x2010, 3, 0, 0xB);
    prepare(console, 0, 0x2000);
    write(console, 2, 0);
    write(console, 0x188, 1);
    write(console, 0x1AA, 0xC001);
    bench.command(0xE, &[0]);
    bench.command(3, &[2]);
    let mut console = bench.console;
    let right = |console: &Console| console.audio.iter().skip(1).step_by(2).any(|&s| s != 0);
    while !right(&console) {
        console.audio.clear();
        console.run_frame();
    }
    use_every_part(&mut console);
    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}

#[test]
fn a_loaded_state_goes_on_as_the_console_did() {
    for_each_seed(|seed| {
        let mut console = noisy_console(seed);
        for frame in 0..seed % 5 {
            console.run_frame();
            stir(&mut console, &mut Random(frame));
        }
        let saved = state(&mut console);
        let mut other = noisy_console(seed + 1);
        // Whatever it did before.
        other.run_frame();
        assert!(other.load_state(&saved), "seed {seed}");
        assert!(state(&mut other) == saved, "seed {seed}: not the same");
        for frame in 0..6 {
            for console in [&mut console, &mut other] {
                stir(console, &mut Random(frame));
                console.run_frame();
            }
            assert!(
                state(&mut console) == state(&mut other),
                "seed {seed}, frame {frame}"
            );
        }
    });
}

/// A program that sends the GPU too much is held up, and the devices fall behind for as
/// long. This is no damage that loading has to repair.
#[test]
fn devices_that_lag_behind_are_not_repaired() {
    for source in [0, 1] {
        let mut console = Console::new(false);
        for _ in 0..5 {
            console.run_frame();
        }
        // Timers that stand still during blanks.
        let now = console.clock;
        console.write_io(0x1F80_1104 + 0x10 * source, 1, 4, now);
        console.clock += 1 << 21;
        let saved = state(&mut console);
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "timer {source}");
    }
}

#[test]
fn damaged_states_do_no_harm() {
    for_each_seed(|seed| {
        let mut random = Random(seed * 99 + 1);
        let mut console = noisy_console(seed);
        for _ in 0..random.below(3) {
            console.run_frame();
        }
        let saved = state(&mut console);
        let small = saved.len() - 0x20_0000;
        for _ in 0..6 {
            let mut damaged = saved.clone();
            for _ in 0..1 + random.below(12) {
                let place = saved.len() - 1 - random.below(small as u32) as usize;
                damaged[place] = [0, 0xFF, 0x80, random.next() as u8][random.below(4) as usize];
            }
            if console.load_state(&damaged) {
                for frame in 0..3 {
                    console.run_frame();
                    stir(&mut console, &mut Random(frame));
                }
                // What came of it is a state like any other.
                let after = state(&mut console);
                assert!(console.load_state(&after));
                assert!(state(&mut console) == after, "seed {seed}: changed");
            }
        }
        assert!(!console.load_state(&saved[..saved.len() - 1]));
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved, "seed {seed}");
    });
}
