//! Permanent ROM deletion and missing-game cleanup. Both remove app data before
//! the DB row. Per-game saves and cloud bases are optional for explicit deletion.

use storage_db::{Connection, Game};
use tauri::{AppHandle, Manager};

use crate::app_state::{lock, AppPaths, AppState};
use crate::cloud_unit_guard::ensure_unit_idle;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::blocking::run_blocking;
use crate::commands::game_data_target::GameDataTarget;
use crate::commands::game_removal_plan::RemovalPlan;
use crate::commands::game_rom_removal::{remove_empty_rom_folder, rom_paths};
use crate::content_hashing::ensure_identified;

enum Removal<'a> {
    Missing {
        strict: bool,
    },
    Delete {
        delete_saves: bool,
        expected_rom_paths: &'a [String],
    },
}

/// Lists the ROM files to show before asking for confirmation.
#[tauri::command]
pub async fn delete_game_rom_paths(app: AppHandle, game_id: i64) -> CommandResult<Vec<String>> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let conn = state.db();
        let game = storage_db::get_game(&conn, game_id)?.ok_or_else(game_gone)?;
        rom_paths(&conn, &game)?.preview()
    })
    .await
}

/// Permanently deletes the confirmed ROM files and the library entry.
#[tauri::command]
pub async fn delete_game(
    app: AppHandle,
    game_id: i64,
    delete_saves: bool,
    expected_rom_paths: Vec<String>,
) -> CommandResult<()> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        if delete_saves {
            // Saves are found by the game's content; without it there are none to delete.
            match ensure_identified(&state, game_id) {
                Ok(true) => {}
                Ok(false) => return Err(CommandError::invalid("Deleting the game was cancelled.")),
                Err(err) => {
                    tracing::warn!(game_id, err = %err.message, "game not read before its removal");
                }
            }
        }
        let removal = Removal::Delete {
            delete_saves,
            expected_rom_paths: &expected_rom_paths,
        };
        remove_games(&state, &[game_id], removal).map(|_| ())
    })
    .await
}

/// Removes one missing game; `invalid` when the id is unknown or the ROM is present.
#[tauri::command]
pub async fn remove_missing_game(app: AppHandle, game_id: i64) -> CommandResult<()> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        remove_games(&state, &[game_id], Removal::Missing { strict: true }).map(|_| ())
    })
    .await
}

/// Removes every visible missing game; returns how many were removed.
#[tauri::command]
pub async fn remove_all_missing_games(app: AppHandle) -> CommandResult<usize> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let ids = storage_db::visible_missing_game_ids(&state.db())?;
        remove_games(&state, &ids, Removal::Missing { strict: false })
    })
    .await
}

/// Files first, then the row: a failed file delete keeps the row so the user can
/// retry. Holds the scan lock (a rescan could restore or take over a row mid-way)
/// and the session lock (neither Play nor a cloud unit can start on a game being
/// removed).
fn remove_games(state: &AppState, ids: &[i64], removal: Removal<'_>) -> CommandResult<usize> {
    let scan = lock(&state.scan_cancel);
    if scan.is_some() {
        return Err(CommandError::new(
            "scan",
            "Wait for the scan to finish (or cancel it) before removing games.",
        ));
    }
    // The worker writes cache files before registering them in the DB.
    let artwork = lock(&state.artwork_cancel);
    if artwork.is_some() {
        return Err(CommandError::new(
            "artwork",
            "Wait for the artwork fetch to finish (or cancel it) before removing games.",
        ));
    }
    let session = lock(&state.session);
    let mut removed = 0;
    for (index, &game_id) in ids.iter().enumerate() {
        let conn = state.db();
        let game = storage_db::get_game(&conn, game_id)?;
        let game = match removal {
            Removal::Missing { strict } => match game {
                Some(game) if game.missing => game,
                _ if !strict => continue,
                _ => {
                    return Err(CommandError::invalid(
                        "Only games whose ROM file is missing can be removed.",
                    ))
                }
            },
            Removal::Delete { .. } => game.ok_or_else(game_gone)?,
        };
        ensure_unit_idle(
            session.as_ref(),
            &state.cloud,
            game_id,
            &GameDataTarget::from_game(&game),
        )?;
        removed += usize::from(remove_game(
            &conn,
            &state.paths,
            &game,
            &ids[index..],
            &removal,
        )?);
    }
    Ok(removed)
}

fn game_gone() -> CommandError {
    CommandError::invalid("This game is no longer in the library.")
}

fn remove_game(
    conn: &Connection,
    paths: &AppPaths,
    game: &Game,
    pending: &[i64],
    removal: &Removal<'_>,
) -> CommandResult<bool> {
    let game_id = game.id;
    let plan = RemovalPlan::load(conn, game, pending)?;
    let delete_saves = match removal {
        Removal::Missing { .. } => true,
        Removal::Delete {
            delete_saves,
            expected_rom_paths,
        } => {
            rom_paths(conn, game)?.delete(expected_rom_paths)?;
            remove_empty_rom_folder(conn, game)?;
            *delete_saves
        }
    };
    plan.delete_files(&paths.data_root, &paths.artwork_dir, delete_saves)
        .map_err(|err| {
            CommandError::new("storage", format!("Cannot delete the game's data: {err}"))
        })?;
    let removed = match removal {
        Removal::Missing { .. } => storage_db::delete_missing_game(conn, game_id)?,
        Removal::Delete { .. } => storage_db::delete_game(conn, game_id)?,
    };
    if removed {
        tracing::info!(game_id, "game removed");
    }
    Ok(removed)
}

#[cfg(test)]
#[path = "missing_game_removal_commands_tests.rs"]
mod tests;
