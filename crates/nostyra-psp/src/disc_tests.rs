//! Discs that are damaged or cut off do no harm: they are refused, or the program finds that
//! some of it cannot be read.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::path::Path;

use disc_image::test_psp_containers::dvd_chd;
use nostyra_core_kit::{Input, Machine, Outputs};

use super::{Disc, SECTOR};
use crate::console::Console;
use crate::stick::Folder;

/// Numbers without a pattern, always the same ones.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % limit
    }
}

fn rom(name: &str) -> Vec<u8> {
    let roms = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-assets/roms");
    std::fs::read(roms.join(name)).unwrap()
}

/// Reads all that there is, as programs do. How many files there were.
fn read_all(disc: &mut Disc, folder: &[String]) -> usize {
    let Some(entry) = disc.find(folder) else {
        return 0;
    };
    let mut files = 0;
    for entry in disc.list(entry.sector, entry.size).into_iter().take(50) {
        let mut path = folder.to_vec();
        path.push(entry.name);
        if !entry.is_directory {
            let size = entry.size.min(1 << 20) as usize;
            files += usize::from(disc.read(entry.sector, 0, size).is_ok());
            let _ = disc.program(&path.join("/"));
        } else if path.len() < 4 {
            files += read_all(disc, &path);
        }
    }
    files
}

/// Opens the disc and lets its program run. Whether it could, and how many files it has.
fn play(path: &Path, file: &[u8]) -> (bool, usize) {
    std::fs::write(path, file).unwrap();
    let files = Disc::open(path).map_or(0, |mut disc| read_all(&mut disc, &[]));
    let console = Console::open(path);
    if let Ok(mut console) = console {
        let outputs = Outputs {
            video: true,
            audio: true,
        };
        console.step(&Input::NONE, outputs);
        return (true, files);
    }
    (false, files)
}

#[test]
fn damaged_discs_do_no_harm() {
    let folder = Folder::new("discs");
    let iso = rom("nostyra-test-psp.iso");
    let kinds = [
        ("iso", iso.clone(), 16 * SECTOR..28 * SECTOR),
        ("cso", rom("nostyra-test-psp.cso"), 0..160),
        ("chd", dvd_chd(&iso, true), 0..200),
    ];
    let rounds = std::env::var("ROUNDS").ok().and_then(|it| it.parse().ok());
    for (seed, (kind, good, structure)) in (0..).zip(kinds) {
        let path = folder.0.join(format!("disc.{kind}"));
        let (runs, files) = play(&path, &good);
        assert!(runs && files > 0, "{kind}");
        let mut random = Random(seed * 2 + 31);
        let mut refused = 0;
        for i in 0..rounds.unwrap_or(150) {
            let mut damaged = good.clone();
            for _ in 0..1 + random.below(6) {
                let at = match random.below(4) {
                    0 => random.below(good.len()),
                    _ => structure.start + random.below(structure.len()),
                };
                damaged[at] = match random.below(3) {
                    0 => 0xFF,
                    1 => damaged[at] ^ 1 << random.below(8),
                    _ => random.below(256) as u8,
                };
            }
            if i % 4 == 0 {
                damaged.truncate(random.below(good.len()));
            }
            refused += u32::from(!play(&path, &damaged).0);
        }
        assert!(refused > 0, "{kind}");
    }
}
