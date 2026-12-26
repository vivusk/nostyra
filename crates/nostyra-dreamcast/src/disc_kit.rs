//! A disc for tests: 16 sectors of data and two audio tracks, in which every sample is another
//! one.

use std::path::{Path, PathBuf};

const SAMPLES: u32 = 588;
/// The first sectors of both audio tracks, and the end of the disc.
pub const SECOND: u32 = 150 + 16;
pub const THIRD: u32 = SECOND + 6;
pub const END: u32 = THIRD + 5;
/// Sectors of the second track before the third one's gap.
const GAP: u32 = 4;
/// Where that gap begins.
pub const PAUSE: u32 = SECOND + GAP;

pub fn sample(number: u32) -> [i16; 2] {
    [(number * 7 + 1) as i16, (number * 5) as i16 ^ 0x5555]
}

/// Removed when the test is over.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nostyra-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A sector as it is on the disc: what the drive does not give to programs is not 0 either.
fn raw(data: &[u8]) -> Vec<u8> {
    let mut sector = vec![0x55; 2352];
    sector[..16].copy_from_slice(b"\0\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\x02\0\x01");
    sector[16..16 + data.len()].copy_from_slice(data);
    sector
}

/// `number` makes it another disc. It has a head, but no program.
pub fn write_disc(folder: &Path, number: u8) -> PathBuf {
    let mut data = vec![0; 16 * 2048];
    data[..15].copy_from_slice(b"SEGA SEGAKATANA");
    data[0x80] = number;
    let data: Vec<u8> = data.chunks(2048).flat_map(raw).collect();
    let music: Vec<u8> = (0..(END - SECOND) * SAMPLES)
        .flat_map(sample)
        .flat_map(i16::to_le_bytes)
        .collect();
    let sheet = format!(
        "FILE \"data{number}.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n\
        FILE \"music.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n\
        TRACK 03 AUDIO\n    INDEX 00 00:00:0{GAP}\n    INDEX 01 00:00:06\n"
    );
    let path = folder.join(format!("disc{number}.cue"));
    std::fs::write(folder.join(format!("data{number}.bin")), data).expect("data");
    std::fs::write(folder.join("music.bin"), music).expect("music");
    std::fs::write(&path, sheet).expect("sheet");
    path
}
