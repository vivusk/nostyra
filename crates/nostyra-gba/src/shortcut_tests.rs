//! What saves time must not change anything: loops skipped, two instructions in one step,
//! lines kept from the last frame, and frames without picture or sound.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::test_programs::{noisy_console, seeds, state};

fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).position(|(a, b)| a != b)
}

/// Some keys now and then.
fn keys(frame: u32) -> u16 {
    if frame % 40 < 4 {
        0x9
    } else {
        0
    }
}

fn compare_with_plain(name: &str, mut fast: Console, mut plain: Console, frames: u32) {
    plain.waiting.no_shortcuts = true;
    for frame in 0..frames {
        fast.run_frame(keys(frame), true);
        plain.ppu.forget_lines();
        plain.run_frame(keys(frame), true);
        let differs = first_difference(&state(&mut fast), &state(&mut plain));
        assert_eq!(differs, None, "{name}, frame {frame}: first different byte");
        assert!(fast.picture() == plain.picture(), "{name}, frame {frame}");
        assert!(fast.audio() == plain.audio(), "{name}, frame {frame}");
        fast.audio().clear();
        plain.audio().clear();
    }
}

#[test]
fn shortcuts_change_nothing() {
    let mut pictures = Vec::new();
    let (mut loud, mut busy) = (0, 0);
    for seed in seeds() {
        let new = || noisy_console(b"", seed);
        let name = format!("seed {seed}");
        compare_with_plain(&name, new(), new(), 8);
        let mut console = new();
        for _ in 0..8 {
            console.run_frame(0, true);
        }
        let interrupts = u32::from_le_bytes(console.work_ram()[..4].try_into().unwrap());
        assert!(interrupts > 5, "{name}: only {interrupts} interrupts");
        busy += u32::from(interrupts > 500);
        loud += u32::from(console.audio().iter().any(|s| s.unsigned_abs() > 1000));
        pictures.push(console.picture().to_vec());
    }
    pictures.retain(|picture| picture.iter().any(|&pixel| pixel != picture[0]));
    assert!(busy > seeds().end / 2, "only {busy} are interrupted much");
    assert!(loud > seeds().end / 2, "only {loud} can be heard");
    let seen = pictures.len() as u32;
    assert!(seen > seeds().end / 2, "only {seen} show something");
}

fn compare_with_unseen(name: &str, mut seen: Console, mut unseen: Console, frames: u32) {
    unseen.set_muted(true);
    for frame in 0..frames {
        seen.run_frame(keys(frame), true);
        unseen.run_frame(keys(frame), false);
        let differs = first_difference(&state(&mut seen), &state(&mut unseen));
        assert_eq!(differs, None, "{name}, frame {frame}: first different byte");
    }
    // The first frame that is shown again is complete.
    unseen.set_muted(false);
    seen.run_frame(0, true);
    unseen.run_frame(0, true);
    assert!(seen.picture() == unseen.picture(), "{name}");
}

#[test]
fn games_do_not_notice_missing_pictures_and_sound() {
    for seed in seeds() {
        let new = || noisy_console(b"", 1000 + seed);
        compare_with_unseen(&format!("seed {seed}"), new(), new(), 6);
    }
}

/// The same with real games: `NOSTYRA_GBA_GAMES=<folder> cargo test --release -p nostyra-gba
/// real_games`.
#[test]
fn real_games_run_the_same_without_shortcuts() {
    let Some(folder) = std::env::var_os("NOSTYRA_GBA_GAMES") else {
        eprintln!("skipped: NOSTYRA_GBA_GAMES is not set");
        return;
    };
    let threads: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|end| end == "gba"))
        .map(|path| {
            std::thread::spawn(move || {
                let rom = std::fs::read(&path).unwrap();
                let name = path.display().to_string();
                let new = || Console::new(&Cartridge::parse(&rom).unwrap());
                compare_with_plain(&name, new(), new(), 3000);
                compare_with_unseen(&name, new(), new(), 3000);
            })
        })
        .collect();
    assert!(!threads.is_empty());
    for thread in threads {
        thread.join().unwrap();
    }
}
