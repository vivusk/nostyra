//! The first memory card of a PlayStation 2 game on our own core. PCEE2 keeps one card for
//! all games, ours one for each: a game that has none yet starts with a copy of PCEE2's, so
//! that saves made before our core became the default are there.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use ipc_protocol::{copy_atomically, OWN_PS2_CARD_FILE_NAME};
use system_catalog::{NOSTYRA_PS2, PS2_MEMCARD_SUBDIR};

use crate::runner_data_paths::RunnerDataPaths;

/// PCEE2's card in slot 1.
const SHARED_CARD: &str = "Mcd001.ps2";
/// 8 MB with the check bytes behind every page: the only size our core takes.
const CARD_BYTES: u64 = 8_650_752;
/// At the start of a card that a game has formatted; a new one holds nothing to copy.
const FORMATTED: &[u8] = b"Sony PS2 Memory Card Format ";

/// To be called before the core is loaded. Returns a line for the player when a card was
/// copied. A copy that fails does not stop the game, which starts with an empty card then.
pub fn bring_over(paths: &RunnerDataPaths) -> Option<String> {
    if paths.core.id != NOSTYRA_PS2.id {
        return None;
    }
    let card = paths.saves_dir.join(OWN_PS2_CARD_FILE_NAME);
    let shared = paths.system_dir.join(PS2_MEMCARD_SUBDIR).join(SHARED_CARD);
    if card.exists() || !is_formatted_card(&shared).unwrap_or(false) {
        return None;
    }
    match copy_atomically(&shared, &card) {
        Ok(()) => Some("Memory card copied from PCEE2".to_owned()),
        Err(err) => {
            tracing::error!(%err, "cannot copy the memory card of PCEE2");
            Some("The memory card of PCEE2 could not be copied".to_owned())
        }
    }
}

fn is_formatted_card(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut start = [0; FORMATTED.len()];
    file.read_exact(&mut start)?;
    Ok(start == FORMATTED && file.metadata()?.len() == CARD_BYTES)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code: panics are the failure signal

    use std::fs;

    use system_catalog::{CoreSpec, PCEE2, PS2};

    use super::*;
    use crate::runner_real_core_suite::scratch;

    fn paths(core: &'static CoreSpec, data: &Path) -> RunnerDataPaths {
        RunnerDataPaths::resolve(Some(data), Path::new("Game.iso"), (&PS2, core), Some("ab"))
            .unwrap()
    }

    /// A card of the right size that begins with `start`.
    fn put_shared_card(paths: &RunnerDataPaths, start: &[u8]) {
        let folder = paths.system_dir.join(PS2_MEMCARD_SUBDIR);
        fs::create_dir_all(&folder).unwrap();
        let mut card = start.to_vec();
        card.resize(CARD_BYTES as usize, 0xff);
        fs::write(folder.join(SHARED_CARD), card).unwrap();
    }

    #[test]
    fn a_game_without_a_card_starts_with_the_one_of_pcee2() {
        let data = scratch("ps2-first-card");
        let own = paths(&NOSTYRA_PS2, data.path());
        let card = own.saves_dir.join(OWN_PS2_CARD_FILE_NAME);
        assert_eq!(bring_over(&own), None, "PCEE2 has never run");
        put_shared_card(&own, &[0xff]);
        assert_eq!(bring_over(&own), None, "nothing on that card");
        put_shared_card(&own, FORMATTED);
        assert_eq!(bring_over(&paths(&PCEE2, data.path())), None);
        assert!(!card.exists());

        assert_eq!(bring_over(&own).unwrap(), "Memory card copied from PCEE2");
        assert!(is_formatted_card(&card).unwrap());
        fs::write(&card, b"progress on our core").unwrap();
        assert_eq!(bring_over(&own), None, "never over a card of ours");
        assert_eq!(fs::read(&card).unwrap(), b"progress on our core");
    }

    #[test]
    fn a_file_that_is_no_whole_card_is_left_alone() {
        let data = scratch("ps2-first-card-short");
        let own = paths(&NOSTYRA_PS2, data.path());
        let folder = own.system_dir.join(PS2_MEMCARD_SUBDIR);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(SHARED_CARD), FORMATTED).unwrap();
        assert_eq!(bring_over(&own), None);
    }
}
