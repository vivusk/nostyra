//! What a large game says about itself in a few small reads, so that a scan can show it
//! before its hashes are known: hashing reads the whole file, which takes minutes for a
//! folder of discs on a slow drive.

use std::path::{Path, PathBuf};

use system_catalog::{DiscSignature, HeaderRule, SystemSpec};

use crate::disc_game_identity::{read_disc_facts, DiscFacts};
use crate::game_identity::{GameIdentity, IdentityError};
use crate::nds_game_code::cartridge_serial;
use crate::rom_archive::is_rom_archive;
use crate::rom_file_hasher::{hash_file_while, RomHashes};
use crate::serial_match_keys::serial_rule;

/// The identity of a game whose hashes are still to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickIdentity {
    /// Everything but the hashes: `crc32` and `sha1` are empty, `size` is right.
    pub identity: GameIdentity,
    /// The file that the hashes are of (a disc's data track).
    source: PathBuf,
}

/// The identity of the game at `path` without its hashes, if hashing reads more than
/// `above` bytes. `None` for all others: [`crate::game_identity`] is quick enough for them
/// (small files, archives, dumps that are rearranged first, discs that are never hashed).
pub fn quick_identity(
    path: &Path,
    system: &SystemSpec,
    above: u64,
) -> Result<Option<QuickIdentity>, IdentityError> {
    if is_rom_archive(path) {
        return Ok(None);
    }
    let read = |err: &dyn std::fmt::Display| IdentityError::Read(err.to_string());
    let facts = match serial_rule(system) {
        Some(DiscSignature::PlayStation2 | DiscSignature::GameCube | DiscSignature::Wii) => {
            return Ok(None);
        }
        Some(signature) => Some(read_disc_facts(path, signature).map_err(|err| read(&err))?),
        None if system.header_rule == HeaderRule::None => None,
        None => return Ok(None),
    };
    let disc = facts.is_some();
    let DiscFacts {
        serial,
        title,
        source,
    } = facts.unwrap_or_else(|| DiscFacts {
        serial: cartridge_serial(path, system),
        title: None,
        source: path.to_path_buf(),
    });
    let size = content_file_source::len(&source).map_err(|err| read(&err))?;
    // A larger cartridge is an error, which the usual way reports.
    if size <= above || (!disc && size > system.max_bytes) {
        return Ok(None);
    }
    Ok(Some(QuickIdentity {
        identity: GameIdentity {
            hashes: RomHashes {
                crc32: String::new(),
                sha1: String::new(),
                size,
            },
            headerless: None,
            serial,
            own_title: title,
            disc,
        },
        source,
    }))
}

impl QuickIdentity {
    /// Reads the hashes: the result is what [`crate::game_identity`] gives. `goes_on` is asked
    /// after every piece, with the bytes read so far; `None` when it said no.
    pub fn read_hashes(
        self,
        goes_on: &dyn Fn(u64) -> bool,
    ) -> std::io::Result<Option<GameIdentity>> {
        let hashes = hash_file_while(&self.source, goes_on)?;
        Ok(hashes.map(|hashes| GameIdentity {
            hashes,
            ..self.identity
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_identity;
    use system_catalog::{DREAMCAST, NDS, PSP, PSX, SNES};

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-assets/roms")
            .join(name)
    }

    /// Whatever is shown first, the whole identity is the one a game always had.
    #[test]
    fn the_hashes_complete_the_usual_identity() {
        for (file, system) in [
            ("nostyra-test-psx.cue", &PSX),
            ("nostyra-test-dc.gdi", &DREAMCAST),
            ("nostyra-test-psp.iso", &PSP),
            ("nostyra-test.nds", &NDS),
        ] {
            let path = asset(file);
            let usual = game_identity(&path, system).unwrap();
            let quick = quick_identity(&path, system, 0).unwrap().unwrap();
            assert_eq!(quick.identity.serial, usual.serial, "{file}");
            assert_eq!(quick.identity.hashes.size, usual.hashes.size, "{file}");
            assert!(quick.identity.hashes.sha1.is_empty());
            let size = usual.hashes.size;
            assert_eq!(quick_identity(&path, system, size).unwrap(), None, "{file}");
            assert_eq!(quick.read_hashes(&|_| true).unwrap(), Some(usual), "{file}");
        }
    }

    #[test]
    fn reading_can_be_stopped() {
        let quick = quick_identity(&asset("nostyra-test.nds"), &NDS, 0);
        assert_eq!(
            quick.unwrap().unwrap().read_hashes(&|_| false).unwrap(),
            None
        );
    }

    #[test]
    fn games_with_a_header_rule_are_read_as_before() {
        let quick = quick_identity(&asset("nostyra-test.sfc"), &SNES, 0);
        assert_eq!(quick.unwrap(), None);
    }
}
