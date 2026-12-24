//! The in-game saves of a game are copied before a core plays it for the first time
//! after another one (`ipc_protocol::backup_before_core_switch`): which cores share the
//! system comes from the registry.

use ipc_protocol::backup_before_core_switch;
use system_catalog::cores_for_system;

use crate::runner_data_paths::RunnerDataPaths;

/// Makes the copies that are due for `paths.core`; to be called before the core is
/// loaded. Returns a line for the player when there is something to tell. A copy that
/// fails does not stop the game: cores of one system write the same formats, and the
/// next start tries again.
pub fn back_up(paths: &RunnerDataPaths) -> Option<String> {
    let core = paths.core;
    let others: Vec<&str> = cores_for_system(paths.system.id)
        .into_iter()
        .map(|other| other.id)
        .filter(|&id| id != core.id)
        .collect();
    let default = paths.system.default_core_id;
    match backup_before_core_switch(&paths.saves_dir, core.id, default, &others, None) {
        Ok(backup) if backup.copies.is_empty() => None,
        Ok(backup) => {
            tracing::info!(?backup, "in-game save backed up");
            Some(if backup.first_start {
                let core = core.display_name;
                format!("In-game save backed up before first use with {core}")
            } else {
                "In-game save backed up".to_owned()
            })
        }
        Err(err) => {
            tracing::error!(%err, "cannot back up the in-game save");
            Some("The in-game save could not be backed up".to_owned())
        }
    }
}

#[cfg(test)]
#[path = "core_switch_save_backup_tests.rs"]
mod tests;
