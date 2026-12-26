//! A disc for tests: 16 sectors of data and two audio tracks, in which every sample is another
//! one.

use std::path::{Path, PathBuf};

const SAMPLES: u32 = 588;
/// The first sectors of both audio tracks, and the end of the disc.
pub const SECOND: u32 = 150 + 16;
pub const THIRD: u32 = SECOND + 6;
pub const END: u32 = THIRD + 5;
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

/// `number` makes it another disc.
pub fn write_disc(folder: &Path, number: u8) -> PathBuf {
    let mut data = vec![0; 16 * 2048];
    data[..15].copy_from_slice(b"SEGA SEGAKATANA");
    data[0x80] = number;
    let music: Vec<u8> = (0..(END - SECOND) * SAMPLES)
        .flat_map(sample)
        .flat_map(i16::to_le_bytes)
        .collect();
    let sheet = format!(
        "FILE \"data{number}.bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n\
        FILE \"music.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n\
        TRACK 03 AUDIO\n    INDEX 01 00:00:06\n"
    );
    let path = folder.join(format!("disc{number}.cue"));
    std::fs::write(folder.join(format!("data{number}.bin")), data).expect("data");
    std::fs::write(folder.join("music.bin"), music).expect("music");
    std::fs::write(&path, sheet).expect("sheet");
    path
}
