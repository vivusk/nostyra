//! Programs that write anything anywhere, on every kind of cartridge: what the console's
//! shortcuts leave out must not show.

use nostyra_core_kit::SavedState;

use crate::cart2600::Scheme;
use crate::console2600::Console2600;
use crate::fuzz7800_tests as atari7800;
use crate::libretro_core::Console;
use crate::palette;

/// Every kind of cartridge, with a size.
pub const CARTS: &[(Scheme, usize)] = &[
    (Scheme::Plain, 0x800),
    (Scheme::Plain, 0x1000),
    (Scheme::PlainRam, 0x1000),
    (Scheme::Cv, 0x800),
    (Scheme::F8 { ram: false }, 0x2000),
    (Scheme::F8 { ram: true }, 0x2000),
    (Scheme::F6 { ram: false }, 0x4000),
    (Scheme::F6 { ram: true }, 0x4000),
    (Scheme::F4 { ram: false }, 0x8000),
    (Scheme::F4 { ram: true }, 0x8000),
    (Scheme::Fa, 0x3000),
    (Scheme::E0, 0x2000),
    (Scheme::E7, 0x4000),
    (Scheme::Fe, 0x2000),
    (Scheme::Tiger, 0x8000),
    (Scheme::TigerRam, 0x8000),
    (Scheme::Dpc, 0x2800),
    (Scheme::Ua, 0x2000),
    (Scheme::Econo, 0x2000),
    (Scheme::Wickstead, 0x2000),
    (Scheme::Megaboy, 0x1_0000),
    (Scheme::Ef { ram: false }, 0x1_0000),
    (Scheme::Ef { ram: true }, 0x1_0000),
    (Scheme::Df { ram: false }, 0x2_0000),
    (Scheme::Df { ram: true }, 0x2_0000),
    (Scheme::Bf { ram: false }, 0x4_0000),
    (Scheme::Bf { ram: true }, 0x4_0000),
    (Scheme::Superbank, 0x2_0000),
];

/// Goes through the list in RAM for ever: writes each value to its address, reads here and
/// there and adds that up, and waits a while.
const PROGRAM: &[u8] = &[
    0xA2, 0xFF, 0x9A, // 0xFD00: ldx #0xFF, txs
    0xA0, 0x00, // 0xFD03: ldy #0
    0xA2, 0x3C, // ldx #60
    0xB5, 0x90, // 0xFD07: lda 0x90,x
    0x85, 0x80, // sta 0x80
    0xB5, 0x91, // lda 0x91,x
    0x85, 0x81, // sta 0x81
    0xB5, 0x92, // lda 0x92,x
    0x91, 0x80, // sta (0x80),y
    0x45, 0x02, // eor 2
    0x65, 0x07, // adc 7
    0x4D, 0x84, 0x02, // eor 0x284
    0x6D, 0x80, 0x02, // adc 0x280
    0x45, 0x0C, // eor 0xC
    0x71, 0x82, // adc (0x82),y
    0x45, 0x85, // eor 0x85
    0x85, 0x85, // sta 0x85
    0xB4, 0x93, // ldy 0x93,x
    0x88, // 0xFD27: dey
    0xD0, 0xFD, // bne 0xFD27
    0x24, 0x02, // bit 2
    0xCA, 0xCA, 0xCA, 0xCA, // dex, four times
    0x10, 0xD5, // bpl 0xFD07
    0xAD, 0x84, 0x02, // 0xFD32: lda 0x284
    0xD0, 0xFB, // bne 0xFD32
    0x4C, 0x03, 0xFD, // jmp 0xFD03
];

/// Entries of the list, four bytes each: address, value and how long to wait.
const LIST: usize = 0x10;
const ENTRIES: usize = 16;

pub struct Random(pub u32);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x915F_77F5).wrapping_add(0x1234_5677);
        (self.0 ^ self.0 >> 15) >> 4
    }
}

/// Random bytes, with the program in every part that can be switched.
pub fn rom(size: usize, program: &[u8], nmi: u8) -> Vec<u8> {
    let mut random = Random(size as u32);
    let mut rom: Vec<u8> = (0..size).map(|_| random.next() as u8).collect();
    for part in rom.as_chunks_mut::<0x400>().0 {
        part[0x100..][..program.len()].copy_from_slice(program);
        part[0x3FA..].copy_from_slice(&[nmi, 0xFD, 0, 0xFD, 0, 0xFD]);
    }
    rom
}

/// How many there are for both consoles.
pub const ALL_CARTS: usize = CARTS.len() + atari7800::CARTS.len();

pub fn rom_size(index: usize) -> usize {
    match CARTS.get(index) {
        Some(&(_, size)) => size,
        None => atari7800::CARTS[index - CARTS.len()].1,
    }
}

/// First those for the 2600, then those for the 7800.
pub fn cartridge(index: usize) -> Console {
    let size = rom_size(index);
    let rom = if index < CARTS.len() {
        rom(size, PROGRAM, 0)
    } else {
        rom(size, atari7800::PROGRAM, atari7800::NMI)
    };
    cartridge_with(index, &rom)
}

pub fn cartridge_with(index: usize, rom: &[u8]) -> Console {
    let Some(&(scheme, _)) = CARTS.get(index) else {
        return atari7800::cartridge(index - CARTS.len(), rom);
    };
    let mut console = Console2600::with_scheme(rom, scheme);
    console.bus.tia.screen.set_palette(palette::ntsc());
    // The processor may be a little into the first line when a state is made.
    console.bus.tia.screen.top = 1;
    Console::Atari2600(Box::new(console), Vec::new())
}

fn address(random: &mut Random) -> u16 {
    let low = random.next() as u16;
    match random.next() & 15 {
        0..=8 => low & 0x3F,
        9 => 0x280 | low & 0x1F,
        10 => 0x1000 | low & 0xFF,
        11..=12 => 0x1FC0 | low & 0x3F,
        13 => [0x220, 0x240, 0x800, 0x840, 0x3E, 0x3F, 0x1FE][usize::from(low) % 7],
        14 => 0x800 | low & 0x3F,
        _ => 0x1000 | low & 0xFFF,
    }
}

/// Something new to do, the same for all.
fn new_list(consoles: &mut [&mut Console], random: &mut Random) {
    let mut list = [0; 4 * ENTRIES];
    for entry in list.as_chunks_mut::<4>().0 {
        let [low, high] = address(random).to_le_bytes();
        *entry = [
            low,
            high,
            random.next() as u8,
            random.next() as u8 & 0x1F | 1,
        ];
    }
    let from = match address(random) {
        // The timer would end the wait for it.
        at if at & 0x1080 == 0x80 => 0x30,
        at => at,
    };
    let pads = [random.next() as u16, random.next() as u16 & 0xF0, 0, 0];
    let seed = random.next();
    for console in consoles {
        match console {
            Console::Atari2600(console, _) => {
                let bus = &mut console.bus;
                bus.ram[LIST..][..list.len()].copy_from_slice(&list);
                bus.ram[2..4].copy_from_slice(&from.to_le_bytes());
                bus.controls.pads = pads;
            }
            Console::Atari7800(console) => {
                console.bus.controls.pads = pads;
                atari7800::new_list(&mut console.bus, &mut Random(seed));
            }
        }
    }
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// Runs a frame and returns its sound.
fn frame(console: &mut Console, render: bool, muted: bool) -> Vec<i16> {
    match console {
        Console::Atari2600(console, _) => {
            console.bus.tia.audio.muted = muted;
            console.run_frame(render);
            let points = console.bus.tia.audio.take();
            points.iter().copied().map(i16::from).collect()
        }
        Console::Atari7800(console) => {
            console.bus.synth.muted = muted;
            console.run_frame(render);
            std::mem::take(&mut console.bus.synth.samples)
        }
    }
}

fn pixels(console: &Console) -> &[u32] {
    match console {
        Console::Atari2600(console, _) => &console.bus.tia.screen.pixels,
        Console::Atari7800(console) => &console.bus.maria.display.pixels,
    }
}

pub fn run_every_loop(console: &mut Console) {
    match console {
        Console::Atari2600(console, _) => console.bus.idle.off = true,
        Console::Atari7800(console) => console.bus.idle.off = true,
    }
}

/// Runs a test with every kind of cartridge, `seeds` times each, or as often as
/// `ATARI_FUZZ_SEEDS` says.
pub fn each_cart(seeds: u32, test: impl Fn(usize, &str, &mut Random) + Sync) {
    let wanted = std::env::var("ATARI_FUZZ_SEEDS").ok();
    let seeds = wanted.and_then(|seeds| seeds.parse().ok()).unwrap_or(seeds);
    let test = &test;
    std::thread::scope(|scope| {
        for index in 0..ALL_CARTS {
            scope.spawn(move || {
                let kind = match CARTS.get(index) {
                    Some(cart) => format!("{cart:?}"),
                    None => format!("7800, {:X?}", atari7800::CARTS[index - CARTS.len()]),
                };
                for seed in 0..seeds {
                    let mut random = Random(index as u32 + (seed << 8));
                    test(index, &format!("{kind}, seed {seed}"), &mut random);
                }
            });
        }
    });
}

#[test]
fn skipped_frames_and_silence_change_nothing() {
    each_cart(1, |index, name, random| {
        let new = || cartridge(index);
        let (mut full, mut lazy) = (new(), new());
        for i in 0..100 {
            new_list(&mut [&mut full, &mut lazy], random);
            frame(&mut full, true, false);
            frame(&mut lazy, random.next() & 1 != 0, random.next() & 1 != 0);
            assert!(state(&mut full) == state(&mut lazy), "{name}, frame {i}");
        }
        frame(&mut full, true, false);
        frame(&mut lazy, true, false);
        assert!(pixels(&full) == pixels(&lazy), "{name}");
    });
}

#[test]
fn skipped_loops_change_nothing() {
    each_cart(1, |index, name, random| {
        let new = || cartridge(index);
        let (mut fast, mut slow) = (new(), new());
        run_every_loop(&mut slow);
        for i in 0..100 {
            new_list(&mut [&mut fast, &mut slow], random);
            let sound = frame(&mut fast, true, false) == frame(&mut slow, true, false);
            assert!(sound, "{name}, frame {i}");
            assert!(pixels(&fast) == pixels(&slow), "{name}, frame {i}");
            assert!(state(&mut fast) == state(&mut slow), "{name}, frame {i}");
        }
    });
}

/// As with run-ahead: a frame in silence, and then back to the state from before it.
#[test]
fn a_loaded_state_goes_on_the_same() {
    each_cart(1, |index, name, random| {
        let new = || cartridge(index);
        let (mut first, mut second, mut other) = (new(), new(), new());
        for i in 0..100 {
            new_list(&mut [&mut first, &mut second, &mut other], random);
            let sound = frame(&mut first, true, false);
            assert!(
                sound == frame(&mut second, true, false),
                "{name}, frame {i}"
            );
            assert!(pixels(&first) == pixels(&second), "{name}, frame {i}");
            let saved = state(&mut first);
            assert!(state(&mut second) == saved, "{name}, frame {i}");
            if i % 4 == 0 {
                frame(&mut second, true, true);
                assert!(second.load_state(&saved));
                // This one has not played what came before.
                assert!(other.load_state(&saved));
                let again = state(&mut other);
                let first = again.iter().zip(&saved).position(|(a, b)| a != b);
                assert_eq!(first, None, "{name}, frame {i}");
            } else {
                frame(&mut other, true, false);
                assert!(pixels(&first) == pixels(&other), "{name}, frame {i}");
                assert!(state(&mut other) == saved, "{name}, frame {i}");
            }
        }
    });
}

#[test]
fn damaged_states_do_no_harm() {
    each_cart(1, |index, _, random| {
        let new = || cartridge(index);
        let mut console = new();
        frame(&mut console, true, false);
        let good = state(&mut console);
        for _ in 0..200 {
            let mut bad = good.clone();
            for _ in 0..100 {
                // The chips are at the end, after most of the RAM.
                let from = bad.len().saturating_sub(500).max(16);
                let at = from + random.next() as usize % (bad.len() - from);
                bad[at] = random.next() as u8;
            }
            console.load_state(&bad);
            new_list(&mut [&mut console], random);
            frame(&mut console, true, false);
            frame(&mut console, false, false);
        }
    });
}
