//! Reads the hashes of a game that a scan listed without them (`games.sha1` is empty). One
//! game at a time, whenever the caller sees fit: a scan never waits for it.

use std::path::Path;
use std::sync::Mutex;

use rom_identity::quick_identity;
use storage_db::{complete_unhashed_game, Connection, UnhashedGame, UpsertOutcome};

use crate::folder_scanner::{DiscoveredFile, ScanFailure};
use crate::library_error::LibraryError;
use crate::library_scan_job::lock;
use crate::scanned_game_builder::{build_scanned_game, scanned_game_from_identity};
use crate::system_catalogs::SystemCatalogs;

/// How [`read_game_hashes`] ended.
#[derive(Debug, PartialEq, Eq)]
pub enum HashesRead {
    Stored(UpsertOutcome),
    /// `goes_on` said no: the game still waits.
    Stopped,
    /// The row has changed or gone meanwhile (a scan, a removal).
    Outdated,
    /// The file cannot be read (drive unplugged, damaged).
    Failed(ScanFailure),
}

/// Reads the file of `game` and stores its hashes with the DAT match that follows from them.
/// `goes_on` gets the bytes read so far and in all, about every megabyte.
pub fn read_game_hashes(
    db: &Mutex<Connection>,
    catalogs: &SystemCatalogs,
    game: &UnhashedGame,
    now: i64,
    goes_on: &dyn Fn(u64, u64) -> bool,
) -> Result<HashesRead, LibraryError> {
    let path = Path::new(&game.rom_path);
    let failed = |reason: String| {
        Ok(HashesRead::Failed(ScanFailure {
            path: path.to_path_buf(),
            reason,
        }))
    };
    let Some(system) = system_catalog::system(&game.platform_id) else {
        return failed(format!("unknown system {}", game.platform_id));
    };
    let file = DiscoveredFile {
        path: game.rom_path.clone(),
        size: u64::try_from(game.file_size).unwrap_or(0),
        mtime_ns: game.file_mtime_ns,
        system,
    };
    let catalog = catalogs.get(system.id);
    let quick = match quick_identity(path, system, 0) {
        Ok(quick) => quick,
        Err(err) => return failed(err.to_string()),
    };
    let row = match quick {
        Some(quick) => {
            let total = quick.identity.hashes.size;
            match quick.read_hashes(&|done| goes_on(done, total)) {
                Ok(Some(identity)) => {
                    scanned_game_from_identity(&file, game.folder_id, catalog, identity)
                }
                Ok(None) => return Ok(HashesRead::Stopped),
                Err(err) => return failed(err.to_string()),
            }
        }
        // The file is another by now: read it as a scan would.
        None => match build_scanned_game(&file, game.folder_id, catalog) {
            Ok(row) => row,
            Err(failure) => return Ok(HashesRead::Failed(failure)),
        },
    };
    let stored = complete_unhashed_game(&mut lock(db), game, &row, now)?;
    Ok(stored.map_or(HashesRead::Outdated, HashesRead::Stored))
}
