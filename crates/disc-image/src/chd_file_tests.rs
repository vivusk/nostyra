#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::io::Cursor;

use super::*;
use crate::test_psp_containers::chd_v5_units;

fn sample() -> Vec<u8> {
    let metas = [(*b"DVD ", String::new()), (*b"NOTE", "text".to_owned())];
    chd_v5_units(&[7; 5 * 2048], 2048, 4096, 5 * 2048, &metas)
}

fn is_fine(chd: Vec<u8>) -> bool {
    check(&mut Cursor::new(chd)).is_ok()
}

/// The sample with other bytes at one place.
fn with(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut chd = sample();
    chd[at..at + bytes.len()].copy_from_slice(bytes);
    chd
}

fn metadata(chd: &[u8]) -> usize {
    u64::from_be_bytes(chd[48..56].try_into().unwrap()) as usize
}

#[test]
fn sizes_that_no_disc_has_are_refused() {
    assert!(is_fine(sample()));
    for size in [1_u64 << 40, u64::MAX] {
        assert!(!is_fine(with(32, &size.to_be_bytes())));
    }
    // As large as a DVD with two layers.
    assert!(is_fine(with(32, &8_543_666_176_u64.to_be_bytes())));
    assert!(!is_fine(with(56, &[0; 4])));
    assert!(!is_fine(with(56, &[0xFF; 4])));
}

#[test]
fn a_packed_table_is_not_larger_than_the_file() {
    let mut chd = with(16, b"zlib");
    chd[124..128].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(!is_fine(chd.clone()));
    chd[124..128].copy_from_slice(&40_u32.to_be_bytes());
    assert!(is_fine(chd));
}

#[test]
fn metadata_has_an_end() {
    let first = metadata(&sample());
    // The next one is the first again.
    assert!(!is_fine(with(first + 8, &(first as u64).to_be_bytes())));
    assert!(!is_fine(with(first + 8, &u64::MAX.to_be_bytes())));
    assert!(!is_fine(with(first + 5, &[0xFF; 3])));
}

#[test]
fn files_that_are_cut_off_are_refused() {
    let chd = sample();
    for size in [0, 7, 8, 14, 50, 123, chd.len() - 20] {
        assert!(!is_fine(chd[..size].to_vec()), "{size}");
    }
}
