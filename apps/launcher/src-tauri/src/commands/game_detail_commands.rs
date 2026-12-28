//! Game Detail page: detail view, favorite, metadata edit/reset, genres, reveal ROM.

use std::path::Path;

use game_library::METADATA_SOURCE_VERSION;
use serde::Serialize;
use storage_db::{ArtworkRecord, GameDetail, UserMetadataEdit};
use tauri::{AppHandle, Manager, State};

use crate::app_state::{unix_now, AppState};
use crate::asset_scope_dirs::with_absolute_art;
use crate::bundled_core_path::bundled_core_dirs;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::blocking::run_blocking;
#[cfg(not(mobile))]
use crate::commands::core_resolution::core_version;
use crate::commands::core_resolution::{chosen_core_for_platform, CoreFallback};
use crate::commands::netplay_eligibility_view::{netplay_support_of, NetplayGameView};
use crate::mobile_rom_uri::display_file_name;

/// `GameDetail` (game with absolute art paths, metadata, stats) plus display extras.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetailView {
    #[serde(flatten)]
    pub detail: GameDetail,
    pub rom_file_name: String,
    /// Core that plays the game's system (`None` for a platform outside the registry).
    pub core_name: Option<String>,
    pub core_version: Option<String>,
    /// The core the user chose when it cannot be used here (`core_name` plays instead).
    pub core_fallback: Option<CoreFallback>,
    /// Play online (M20, registry only): hosting, joining, room cap, offline switch.
    pub netplay: NetplayGameView,
    /// Lookup results per kind (Detail shows "No artwork found" when both are not-found).
    pub artwork: Vec<ArtworkRecord>,
}

fn not_found() -> CommandError {
    CommandError::invalid("This game is no longer in the library.")
}

/// Builds the view for `game_id` (`None` = unknown id).
fn detail_view(state: &AppState, game_id: i64) -> CommandResult<Option<GameDetailView>> {
    let conn = state.db();
    let Some(mut detail) = storage_db::get_game_detail(&conn, game_id)? else {
        return Ok(None);
    };
    detail.game = with_absolute_art(detail.game, &state.paths.artwork_dir);
    let rom_file_name = display_file_name(&detail.game.rom_path);
    let resolution =
        chosen_core_for_platform(&state.paths.data_root, &detail.game.platform_id).ok();
    #[cfg(mobile)]
    let (core_name, core_version) = (
        // No name for a system this app does not play.
        crate::mobile_platform_catalog::plays_on_mobile(&detail.game.platform_id)
            .then_some(resolution.as_ref())
            .flatten()
            .map(|resolution| resolution.core.display_name),
        None,
    );
    #[cfg(not(mobile))]
    let (core_name, core_version) = match &resolution {
        Some(resolution) => (
            Some(resolution.core.display_name),
            core_version(&conn, resolution.core)?,
        ),
        None => (None, None),
    };
    let netplay = netplay_support_of(
        resolution.as_ref().map(|resolution| resolution.core),
        &detail.game.platform_id,
        &bundled_core_dirs(),
    );
    Ok(Some(GameDetailView {
        netplay,
        artwork: storage_db::get_artwork(&conn, game_id)?,
        detail,
        rom_file_name,
        core_name: core_name.map(|name| format!("{name} (libretro)")),
        core_version,
        core_fallback: resolution.and_then(|resolution| resolution.fallback),
    }))
}

/// Detail of one game; `None` when the id is unknown (the page shows a notice).
#[tauri::command]
pub fn get_game_detail(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Option<GameDetailView>> {
    detail_view(&state, game_id)
}

#[tauri::command]
pub fn set_favorite(state: State<'_, AppState>, game_id: i64, favorite: bool) -> CommandResult<()> {
    if storage_db::set_favorite(&state.db(), game_id, favorite)? {
        Ok(())
    } else {
        Err(not_found())
    }
}

/// Saves the user's metadata (validated, capped); the row is frozen until reset.
#[tauri::command]
pub fn update_game_metadata(
    state: State<'_, AppState>,
    game_id: i64,
    edit: UserMetadataEdit,
) -> CommandResult<GameDetailView> {
    if storage_db::get_game(&state.db(), game_id)?.is_none() {
        return Err(not_found());
    }
    storage_db::update_user_metadata(
        &state.db(),
        game_id,
        &edit,
        METADATA_SOURCE_VERSION,
        unix_now(),
    )?;
    detail_view(&state, game_id)?.ok_or_else(not_found)
}

/// "Reset to database values": deletes the row, then re-applies the vendored metadat
/// when the game is No-Intro-matched and known to it (else the fields stay empty).
#[tauri::command]
pub async fn reset_game_metadata(app: AppHandle, game_id: i64) -> CommandResult<GameDetailView> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let game = storage_db::get_game(&state.db(), game_id)?.ok_or_else(not_found)?;
        storage_db::delete_metadata(&state.db(), game_id)?;
        let indexed = game.dat_name.as_deref().and_then(|dat_name| {
            state.catalogs.open().metadata_for_game(
                &game.platform_id,
                Some(dat_name),
                &game.crc32,
                game.serial.as_deref(),
            )
        });
        if let Some((record, version)) = indexed {
            storage_db::upsert_from_index(&state.db(), game_id, &record, version, unix_now())?;
        }
        detail_view(&state, game_id)?.ok_or_else(not_found)
    })
    .await
}

/// Genres of visible games, A–Z (Library filter, Edit dialog suggestions).
#[tauri::command]
pub fn list_genres(state: State<'_, AppState>) -> CommandResult<Vec<String>> {
    Ok(storage_db::list_genres(&state.db())?)
}

/// Shows the ROM in the OS file manager. The path comes from the database only.
#[tauri::command]
pub async fn reveal_rom_in_folder(app: AppHandle, game_id: i64) -> CommandResult<()> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let game = storage_db::get_game(&state.db(), game_id)?.ok_or_else(not_found)?;
        if !Path::new(&game.rom_path).exists() {
            return Err(CommandError::invalid(
                "The ROM file was not found. Rescan your library.",
            ));
        }
        tauri_plugin_opener::reveal_item_in_dir(&game.rom_path)
            .map_err(|err| CommandError::new("invalid", format!("Cannot open the folder: {err}")))
    })
    .await
}
