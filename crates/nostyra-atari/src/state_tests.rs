//! States of earlier versions have to stay readable.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::fuzz_tests::{cartridge, CARTS};
use crate::save_state::VERSION;

/// What each version saves, as one fingerprint per cartridge of the list. Only add rows and,
/// for new kinds, columns: a changed one means that states made by a release can no longer be
/// read. New or changed fields belong behind `since` with a new `VERSION`.
const LAYOUTS: [[u64; CARTS.len()]; VERSION as usize] = [[
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xC05902334A6BC11E,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xE8435A250E80ADDF,
    0xDBC3F375BBD25182,
    0xB3F934B5EDD3DFA,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xDECD32C57B0F502,
    0x3E6C1CFED86AFDB6,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0x3FEB6F63C6FE2CC2,
    0xDBC3F375BBD25182,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
    0xC1AC502AE0827F02,
    0xDBC3F375BBD25182,
]];

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<Vec<u64>> = (1..=VERSION)
        .map(|version| {
            let describe = |index| {
                let mut codec = StateCodec::describe(version);
                cartridge(index).sync_state(&mut codec, 0);
                codec.fingerprint()
            };
            (0..CARTS.len()).map(describe).collect()
        })
        .collect();
    assert!(
        layouts
            .iter()
            .zip(&LAYOUTS)
            .all(|(found, known)| found == known),
        "a released layout is not what it was; all are now {layouts:#X?}"
    );
}
