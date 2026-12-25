//! Synthetic PS1 eboots (`.pbp`), as homebrew converters make them.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::io::Write;

use crate::cd_image::{to_msf, FIRST_FRAME, RAW_BYTES};
use crate::test_images::pbp_image;

/// Where the sectors begin, behind the lists.
const LISTS_BYTES: usize = 0x10_0000;
const PREGAP: u32 = 150;
const TITLE_BYTES: u32 = 0x400;

/// One disc of raw 2352-byte sectors, every second block compressed: a data track, and a
/// song from frame `song_start` on, with its pregap in the image.
pub fn packed_disc(raw: &[u8], song_start: Option<u32>) -> Vec<u8> {
    let mut image = vec![0; LISTS_BYTES];
    image[..12].copy_from_slice(b"PSISOIMG0000");
    let end = FIRST_FRAME + (raw.len() / RAW_BYTES) as u32;
    let mut entry = |n: usize, control: u8, point: u8, index0: u32, index1: u32| {
        let at = 0x800 + 10 * n;
        image[at] = control;
        image[at + 2] = point;
        image[at + 3..at + 6].copy_from_slice(&to_msf(index0));
        image[at + 7..at + 10].copy_from_slice(&to_msf(index1));
    };
    entry(0, 0x41, 0xA0, 0, 0);
    entry(1, 0x01, 0xA1, 0, 0);
    entry(2, 0x01, 0xA2, 0, end);
    entry(3, 0x41, 1, FIRST_FRAME, FIRST_FRAME);
    if let Some(start) = song_start {
        entry(4, 0x01, 2, start - PREGAP, start);
    }
    for (n, block) in raw.chunks(16 * RAW_BYTES).enumerate() {
        let mut block = block.to_vec();
        block.resize(16 * RAW_BYTES, 0);
        if n % 2 == 0 {
            let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
            encoder.write_all(&block).unwrap();
            block = encoder.finish().unwrap();
        }
        let at = 0x4000 + 32 * n;
        let offset = (image.len() - LISTS_BYTES) as u32;
        image[at..at + 4].copy_from_slice(&offset.to_le_bytes());
        image[at + 4..at + 8].copy_from_slice(&(block.len() as u32).to_le_bytes());
        image.extend(block);
    }
    image
}

/// The file around one disc, or around several.
pub fn eboot(discs: &[Vec<u8>]) -> Vec<u8> {
    let mut file = pbp_image("ME", "SLUS01234");
    let discs_at = file.len() as u32;
    file[0x24..0x28].copy_from_slice(&discs_at.to_le_bytes());
    if discs.len() > 1 {
        let mut title = vec![0; TITLE_BYTES as usize];
        title[..16].copy_from_slice(b"PSTITLEIMG000000");
        let mut start = TITLE_BYTES;
        for (place, disc) in title[0x200..].chunks_mut(4).zip(discs) {
            place.copy_from_slice(&start.to_le_bytes());
            start += disc.len() as u32;
        }
        file.extend(title);
    }
    file.extend(discs.concat());
    file
}
