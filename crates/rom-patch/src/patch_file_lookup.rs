//! Finds the patches for a ROM: same folder, same file name, patch extension,
//! optionally numbered to chain several patches of one format.

use std::path::{Path, PathBuf};

/// Formats in chain order: every BPS first, then UPS, then IPS.
pub const PATCH_EXTENSIONS: [&str; 3] = ["bps", "ups", "ips"];

/// The patch chain for `Game.sfc`, in the order it is applied:
/// `Game.bps`, `Game.bps1`, `Game.bps2`, …, then the same for `ups`, then `ips`
/// (as RetroArch numbers them). Per format the unnumbered file is optional and
/// numbering starts at 1 and stops at the first gap (`ips1`, `ips3` → only `ips1`).
/// Upper-case extensions (`Game.IPS2`) count too.
pub fn find_patches_for_rom(rom: &Path) -> Vec<PathBuf> {
    find_patch_chain(rom, |candidate| {
        candidate.is_file().then(|| candidate.to_owned())
    })
}

/// Resolve the same chain through a caller's file lookup, such as an Android
/// document provider. The candidate paths are relative to the supplied ROM.
pub fn find_patch_chain<T>(rom: &Path, mut lookup: impl FnMut(&Path) -> Option<T>) -> Vec<T> {
    let mut existing = |ext: &str| {
        [ext.to_owned(), ext.to_ascii_uppercase()]
            .into_iter()
            .find_map(|ext| lookup(&rom.with_extension(ext)))
    };
    let mut chain = Vec::new();
    for ext in PATCH_EXTENSIONS {
        chain.extend(existing(ext));
        for number in 1.. {
            match existing(&format!("{ext}{number}")) {
                Some(path) => chain.push(path),
                None => break,
            }
        }
    }
    chain
}
