//! A program that saves on every kind of chip (test-assets/roms/src/nds-chips), started again
//! and again with the file that it left.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::console::Console;
use crate::memory::MAIN;
use crate::state_tests::{run, state};
use nostyra_core_kit::SavedState;

const ROM: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-chips.nds");

const PAGES: u32 = 1;
const ERASES: u32 = 2;
const INFRARED: u32 = 4;

/// Size in KiB (0: 512 bytes), bytes of an address, bytes per write, how it is written.
type Kind = (usize, u8, u16, u32);

const KINDS: [Kind; 10] = [
    (0, 1, 16, 0),
    (8, 2, 32, 0),
    (64, 2, 128, 0),
    (128, 3, 256, 0),
    (32, 2, 0x1000, 0),
    (256, 3, 256, PAGES),
    (512, 3, 256, PAGES),
    (512, 3, 256, ERASES),
    (1024, 3, 256, PAGES),
    (512, 3, 256, PAGES | INFRARED),
];

fn size((kib, ..): Kind) -> usize {
    (kib << 10).max(512)
}

fn rom(kind: Kind) -> Vec<u8> {
    let mut rom = ROM.to_vec();
    let (_, width, page, how) = kind;
    if how & INFRARED != 0 {
        rom[12] = b'I';
    }
    let at = rom.windows(4).position(|name| name == b"CHIP").unwrap() + 4;
    rom[at..at + 4].copy_from_slice(&(size(kind) as u32).to_le_bytes());
    rom[at + 4] = width;
    rom[at + 6..at + 8].copy_from_slice(&page.to_le_bytes());
    rom[at + 8..at + 12].copy_from_slice(&how.to_le_bytes());
    rom
}

/// How the program gets on: stage, number of the save it found, wrong bytes.
fn result(console: &Console) -> [u32; 3] {
    [4, 8, 12].map(|at| console.memory.word(MAIN + 0x3F_F000 + at))
}

/// What a frontend finds in the file.
fn file(console: &mut Console) -> Vec<u8> {
    let len = console.card.backup.len();
    console.card.backup.memory()[..len].to_vec()
}

fn start(kind: Kind, file: &[u8]) -> Console {
    let mut console = Console::start(&rom(kind)).unwrap();
    console.card.backup.memory()[..file.len()].copy_from_slice(file);
    console
}

/// The n-th save, as the program makes it.
fn saved(kind: Kind, n: u8) -> Vec<u8> {
    let first = [b'S', b'A', b'V', b'E', n, 0, 0, 0];
    let bytes = (0..size(kind) as u32).map(|at| {
        let mixed = (at ^ u32::from(n) << 24).wrapping_mul(0x9E37_79B1);
        let other = ((mixed ^ mixed >> 15) >> 8) as u8;
        first.get(at as usize).copied().unwrap_or(other)
    });
    bytes.collect()
}

fn finish(console: &mut Console) {
    for _ in 0..600 {
        if result(console)[0] == 3 {
            return;
        }
        run(console, 1, false);
    }
    panic!("does not come to an end: {:x?}", result(console));
}

#[test]
fn every_chip_keeps_the_saves_of_a_real_program() {
    for kind in KINDS {
        let mut known = Vec::new();
        for n in 0..3 {
            let mut console = start(kind, &known);
            finish(&mut console);
            assert_eq!(result(&console), [3, n, 0], "{kind:?}");
            known = file(&mut console);
            assert!(known == saved(kind, n as u8 + 1), "{kind:?} save {n}");
        }
    }
}

/// The program is ended at every moment of its first writes, and at some later ones: every byte
/// is then the old one, the new one, or erased. The file goes on with a state, too.
#[test]
fn no_moment_is_a_bad_one_to_end_a_real_program() {
    for kind in KINDS {
        let (old, new) = (saved(kind, 1), saved(kind, 2));
        let mut console = start(kind, &old);
        for frame in 0.. {
            run(&mut console, 1, false);
            let is_done = result(&console)[0] == 3;
            if frame > 20 && frame % 16 != 0 && !is_done {
                continue;
            }
            let now = file(&mut console);
            assert!(now.len() >= old.len(), "{kind:?} frame {frame}");
            for (at, byte) in now.iter().enumerate().take(old.len()) {
                let is_fine = *byte == old[at] || *byte == new[at] || *byte == 0xFF;
                assert!(is_fine, "{kind:?} frame {frame} byte {at:x}: {byte:x}");
            }
            let kept = state(&mut console);
            console = Console::start(&rom(kind)).unwrap();
            assert!(console.load_state(&kept));
            if is_done {
                break;
            }
        }
        assert_eq!(result(&console), [3, 1, 0], "{kind:?}");
        assert!(file(&mut console) == new, "{kind:?}");
    }
}
