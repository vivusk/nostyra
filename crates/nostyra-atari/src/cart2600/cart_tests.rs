//! What kind of cartridge a file is for, and how each kind switches.

use super::detect::{detect, Verdict};
use super::{Cart, Scheme};
use crate::console2600::Console2600;
use crate::fuzz_tests::Random;

/// A program that says nothing about its cartridge, followed by some instructions.
fn rom(size: usize, code: &[u8]) -> Vec<u8> {
    let mut rom: Vec<u8> = (0..size).map(|at| (at >> 10) as u8 & 7).collect();
    rom[0x300..][..code.len()].copy_from_slice(code);
    rom
}

/// The same with the first bytes of each bank there twice, as cartridges with RAM have it.
fn with_ram(size: usize, code: &[u8]) -> Vec<u8> {
    let mut rom = rom(size, code);
    for bank in rom.as_chunks_mut::<0x1000>().0 {
        for (at, byte) in bank[..0x100].iter_mut().enumerate() {
            *byte = at as u8 & 0x7F;
        }
    }
    rom
}

/// The kind that a file is taken for if its program then runs.
fn first(rom: &[u8]) -> Option<Scheme> {
    match detect(rom) {
        Verdict::Known(scheme) => Some(scheme),
        Verdict::Guesses(schemes) => schemes.first().copied(),
    }
}

const LDA: u8 = 0xAD;
const LDA_X: u8 = 0xBD;
const STA: u8 = 0x8D;
const JMP: u8 = 0x4C;

#[test]
fn programs_show_what_cartridge_they_are_for() {
    use Scheme::*;
    let cases: &[(Scheme, usize, &[u8])] = &[
        (Plain, 0x800, &[]),
        (Plain, 0x1000, &[]),
        (Cv, 0x800, &[0x9D, 0xFF, 0xF3]),
        (F8 { ram: false }, 0x2000, &[LDA, 0xF9, 0xFF]),
        (E0, 0x2000, &[LDA, 0xE9, 0xFF, LDA, 0xF1, 0xFF]),
        (Tiger, 0x2000, &[0x85, 0x3F, 0x85, 0x3F]),
        (Ua, 0x2000, &[LDA, 0x40, 0x02, LDA, 0x20, 0x02]),
        (Ua, 0x2000, &[LDA, 0xC0, 0x02, LDA, 0xA0, 0x02]),
        (Ua, 0x2000, &[LDA, 0xC0, 0x0F, LDA, 0xA0, 0x0F]),
        (Econo, 0x2000, &[LDA, 0x00, 0x08, LDA, 0x40, 0x08]),
        (Wickstead, 0x2000, &[0xA5, 0x32, JMP]),
        (Wickstead, 0x2000, &[0x24, 0x3F, 0x60]),
        (Dpc, 0x2800, &[]),
        (Fa, 0x3000, &[LDA, 0xFA, 0xFF]),
        (F6 { ram: false }, 0x4000, &[LDA, 0xF6, 0xFF]),
        (E7, 0x4000, &[LDA, 0xE5, 0xFF, LDA, 0xE9, 0xFF]),
        (
            F4 { ram: false },
            0x8000,
            &[LDA, 0xF4, 0xFF, LDA, 0xF5, 0xFF],
        ),
        (Megaboy, 0x1_0000, &[LDA, 0xF0, 0xFF, STA, 0xF0, 0xFF]),
        // An index that is the bank's number.
        (Ef { ram: false }, 0x1_0000, &[LDA_X, 0xE0, 0xFF]),
        (
            Df { ram: false },
            0x2_0000,
            &[LDA_X, 0xC0, 0xFF, LDA_X, 0xC0, 0xFF],
        ),
        (
            Bf { ram: false },
            0x4_0000,
            &[LDA_X, 0x80, 0xFF, LDA_X, 0x80, 0xFF, LDA_X, 0x80, 0xFF],
        ),
        (Superbank, 0x2_0000, &[LDA_X, 0x00, 0x08, LDA_X, 0x00, 0x08]),
    ];
    for &(scheme, size, code) in cases {
        assert_eq!(first(&rom(size, code)), Some(scheme));
    }
    let cases: &[(Scheme, usize, &[u8])] = &[
        (PlainRam, 0x1000, &[STA, 0x05, 0xF0]),
        (F8 { ram: true }, 0x2000, &[LDA, 0xF9, 0xFF]),
        (F6 { ram: true }, 0x4000, &[LDA, 0xF6, 0xFF]),
        (F4 { ram: true }, 0x8000, &[LDA, 0xF4, 0xFF]),
        (
            Df { ram: true },
            0x2_0000,
            &[LDA_X, 0xC0, 0xFF, LDA_X, 0xC0, 0xFF],
        ),
    ];
    for &(scheme, size, code) in cases {
        assert_eq!(first(&with_ram(size, code)), Some(scheme));
    }
    let calls = [0x20, 0, 0xD0, 0x20, 0, 0xF0].repeat(4);
    assert_eq!(first(&rom(0x2000, &calls)), Some(Fe));
    let stores = [0x85, 0x3F, 0x85, 0x3E].repeat(6);
    assert_eq!(first(&rom(0x8000, &stores)), Some(TigerRam));
    // Newer programs say it themselves.
    for (scheme, size, name) in [
        (Bf { ram: false }, 0x4_0000, b"BFBF"),
        (Ef { ram: true }, 0x1_0000, b"EFSC"),
    ] {
        let mut rom = rom(size, &[]);
        rom[size - 8..][..4].copy_from_slice(name);
        assert_eq!(detect(&rom), Verdict::Known(scheme));
    }
}

/// Ms. Pac-Man jumps to $FFF2, close to the addresses that switch E0 cartridges.
#[test]
fn a_jump_is_not_a_touch() {
    let code = [JMP, 0xF2, 0xFF, JMP, 0xF2, 0xFF, LDA, 0xF8, 0xFF];
    assert_eq!(first(&rom(0x2000, &code)), Some(Scheme::F8 { ram: false }));
}

#[test]
fn unknown_files_are_refused() {
    let unknown = Verdict::Guesses(Vec::new());
    for size in [0, 1, 0x7FF, 0x1800, 0x5000, 0x1_0000, 0x2_0000, 0x10_0000] {
        assert_eq!(detect(&vec![0; size]), unknown, "{size:#X} bytes");
    }
    // Cartridges with an ARM processor begin with its program: here loads and stores.
    let mut arm = rom(0x8000, &[LDA, 0xF4, 0xFF].repeat(20));
    for (at, word) in arm[..0xC00].as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *word = (0xE590_0000 | at as u32).to_le_bytes();
    }
    assert_eq!(detect(&arm), unknown);
    // 3E+ says so, whatever the program looks like otherwise.
    for size in [0x4000, 0x8000, 0x1_0000] {
        let mut rom = rom(
            size,
            &[0x85, 0x3F, LDA, 0xF6, 0xFF, LDA, 0xE0, 0xFF].repeat(20),
        );
        rom[size - 0x20..][..4].copy_from_slice(b"TJ3E");
        assert_eq!(detect(&rom), unknown);
    }
}

/// Large files have so much data that something in it looks like anything.
#[test]
fn chance_is_no_evidence() {
    std::thread::scope(|scope| {
        for size in [12, 16, 24, 28, 32, 48, 64, 128, 256, 512] {
            scope.spawn(move || {
                for seed in 0..4 {
                    let mut random = Random(seed * 977 + size as u32);
                    let mut rom: Vec<u8> = (0..size * 1024).map(|_| random.next() as u8).collect();
                    // Programs begin within the cartridge.
                    let at = rom.len() - 3;
                    rom[at] |= 0x10;
                    let verdict = detect(&rom);
                    let guess = matches!(verdict, Verdict::Guesses(_));
                    assert!(guess, "{size} KiB: {verdict:?}");
                    assert!(Console2600::new(&rom, None).is_none(), "{size} KiB");
                }
            });
        }
    });
}

/// Each KiB of these files is filled with its number.
fn cart(size: usize, scheme: Scheme) -> Cart {
    let rom: Vec<u8> = (0..size).map(|at| (at >> 10) as u8).collect();
    Cart::new(&rom, scheme)
}

fn parts(cart: &mut Cart) -> [u8; 4] {
    [0x1080, 0x1480, 0x1880, 0x1D00].map(|at| cart.read(at))
}

#[test]
fn touching_an_address_switches_banks() {
    let mut f8 = cart(0x2000, Scheme::F8 { ram: false });
    assert_eq!(parts(&mut f8), [4, 5, 6, 7]);
    f8.read(0x1FF8);
    assert_eq!(parts(&mut f8), [0, 1, 2, 3]);
    // Writes do it, too, but change nothing else.
    f8.write(0x1FF9, 0xAA);
    assert_eq!(parts(&mut f8), [4, 5, 6, 7]);

    let mut e0 = cart(0x2000, Scheme::E0);
    for (at, expected) in [
        (0x1FE2, [2, 5, 6, 7]),
        (0x1FE8, [2, 0, 6, 7]),
        (0x1FF3, [2, 0, 3, 7]),
    ] {
        e0.read(at);
        assert_eq!(parts(&mut e0), expected);
    }

    let mut tiger = cart(0x8000, Scheme::Tiger);
    tiger.snoop(0x3F, Some(5));
    assert_eq!(parts(&mut tiger), [10, 11, 30, 31]);

    let mut megaboy = cart(0x1_0000, Scheme::Megaboy);
    assert_eq!(parts(&mut megaboy)[0], 60);
    megaboy.read(0x1FF0);
    assert_eq!(parts(&mut megaboy)[0], 0);
}

#[test]
fn cartridge_ram_has_an_address_to_write_and_one_to_read() {
    use Scheme::*;
    for (scheme, size, write, read) in [
        (F8 { ram: true }, 0x2000, 0x1012, 0x1092),
        (Fa, 0x3000, 0x1012, 0x1112),
        (Cv, 0x800, 0x1412, 0x1012),
        (E7, 0x4000, 0x1812, 0x1912),
        (Wickstead, 0x2000, 0x1052, 0x1012),
    ] {
        let mut cart = cart(size, scheme);
        cart.write(write, 0xA5);
        cart.write(read, 0x11);
        let _ = cart.read(read + 1);
        assert_eq!(
            cart.read(read),
            if scheme == Wickstead { 0x11 } else { 0xA5 }
        );
    }
}
