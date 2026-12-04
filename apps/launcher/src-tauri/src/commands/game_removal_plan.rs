//! Local saves, cloud bases, config and artwork owned by a removed game.

use std::io;
use std::path::{Path, PathBuf};

use storage_db::{ArtworkRecord, Connection, Game};

use crate::cloud_unit_guard::remove_unit_bases;
use crate::command_error::CommandResult;
use crate::commands::game_rom_removal::remove_file_if_present;

/// What one removal deletes on disk.
#[derive(Debug)]
pub(super) struct RemovalPlan {
    system: String,
    /// `games.sha1`: the id in the save folder / game config names.
    content_sha1: String,
    /// Cached art, relative to the artwork dir.
    artwork_files: Vec<String>,
    /// Another row has the same content id (a copy of the same game): those
    /// files are kept.
    key_shared: bool,
}

impl RemovalPlan {
    /// `pending` = this game and the ones still to be removed in the same batch:
    /// they do not count as sharing its files.
    pub(super) fn load(conn: &Connection, game: &Game, pending: &[i64]) -> CommandResult<Self> {
        let id = ipc_protocol::content_id(&game.sha1);
        let key_shared = storage_db::game_files_keys(conn, Some(&game.platform_id))?
            .iter()
            .any(|other| {
                !pending.contains(&other.game_id) && ipc_protocol::content_id(&other.sha1) == id
            });
        let artwork_files = storage_db::get_artwork(conn, game.id)?
            .into_iter()
            .filter_map(|ArtworkRecord { local_path, .. }| local_path)
            .collect();
        Ok(Self {
            system: game.platform_id.clone(),
            content_sha1: game.sha1.clone(),
            artwork_files,
            key_shared,
        })
    }

    pub(super) fn delete_files(
        &self,
        data_root: &Path,
        artwork_dir: &Path,
        delete_saves: bool,
    ) -> io::Result<()> {
        for file in &self.artwork_files {
            remove_file_if_present(&artwork_dir.join(file))?;
        }
        let Some(id) = ipc_protocol::content_id(&self.content_sha1) else {
            return Ok(());
        };
        if self.key_shared {
            return Ok(());
        }
        let configs = ipc_protocol::game_config_system_dir(data_root, &self.system);
        if let Some(file) = find_game_entry(&configs, &id, ipc_protocol::GAME_CONFIG_EXT)? {
            remove_file_if_present(&file)?;
        }
        if delete_saves {
            let saves = ipc_protocol::saves_system_dir(data_root, &self.system);
            if let Some(dir) = find_game_entry(&saves, &id, "")? {
                match std::fs::remove_dir_all(&dir) {
                    Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                    _ => {}
                }
            }
            remove_unit_bases(data_root, &self.system, &self.content_sha1)?;
        }
        Ok(())
    }
}

/// Use the shared path naming rule but propagate directory read failures so the
/// user can retry the deletion while the row still exists.
fn find_game_entry(parent: &Path, id: &str, ext: &str) -> io::Result<Option<PathBuf>> {
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let names = entries
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    Ok(
        ipc_protocol::pick_game_entry_name(names.iter().filter_map(|name| name.to_str()), id, ext)
            .map(|name| parent.join(name)),
    )
}
