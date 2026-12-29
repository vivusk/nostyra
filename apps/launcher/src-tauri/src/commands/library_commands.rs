//! Setup state, library folders and game list queries.

use std::path::Path;

use serde::Serialize;
use storage_db::{Game, GameListQuery, LibraryFolder, LibrarySummary};
use tauri::State;

use crate::app_state::{lock, unix_now, AppState};
use crate::asset_scope_dirs::with_absolute_art;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::core_resolution::available_core;

/// What the shell needs on start: first-run or library, plus running jobs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    pub has_folders: bool,
    pub android: bool,
    pub ios: bool,
    /// Every registry core and whether it is installed (none is required to finish
    /// setup: a missing core is offered on first Play of its system).
    pub cores: Vec<CoreSetupStatus>,
    /// Bundled DAT missing/corrupt → every game "needs review".
    pub dat_missing: bool,
    /// Shown read-only in Settings.
    pub data_root: String,
    pub data_folder_change_supported: bool,
    pub scanning: bool,
    pub artwork_fetching: bool,
    pub core_downloading: bool,
    pub active_game_id: Option<i64>,
}

/// One registry core in the setup state.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreSetupStatus {
    pub id: &'static str,
    pub display_name: &'static str,
    /// Downloaded, or shipped with this copy of the app.
    pub installed: bool,
    /// Shipped with the app: never offered for download.
    pub bundled: bool,
    /// Offered as a trial (see `CoreSpec::experimental`).
    pub experimental: bool,
    /// System ids it plays in this edition of the app.
    pub systems: Vec<&'static str>,
}

fn core_setup_statuses(cores_dir: &Path) -> Vec<CoreSetupStatus> {
    let plays = |core: &system_catalog::CoreSpec, id: &str| {
        let shipped = || crate::mobile_platform_catalog::mobile_cores_for_system(id);
        !cfg!(mobile) || shipped().iter().any(|own| own.id == core.id)
    };
    system_catalog::CORES
        .iter()
        .map(|core| {
            let systems = core.systems.iter().copied();
            (core, systems.filter(|id| plays(core, id)).collect())
        })
        .filter(|(_, systems): &(_, Vec<_>)| !systems.is_empty())
        .map(|(core, systems)| CoreSetupStatus {
            id: core.id,
            display_name: core.display_name,
            installed: cfg!(mobile) || available_core(core, cores_dir).is_some(),
            bundled: core.source == system_catalog::CoreSource::Bundled,
            experimental: core.experimental,
            systems,
        })
        .collect()
}

#[tauri::command]
pub fn get_setup_state(state: State<'_, AppState>) -> CommandResult<SetupState> {
    let has_folders = !storage_db::list_library_folders(&state.db())?.is_empty();
    Ok(SetupState {
        has_folders,
        android: cfg!(target_os = "android"),
        ios: cfg!(target_os = "ios"),
        cores: core_setup_statuses(&state.paths.cores_dir),
        #[cfg(target_os = "ios")]
        dat_missing: state.catalogs.open().dat_missing_for(
            &system_catalog::IOS_SYSTEMS
                .iter()
                .map(|system| system.id)
                .collect::<Vec<_>>(),
        ),
        #[cfg(target_os = "android")]
        dat_missing: state.catalogs.open().dat_missing_for(&[
            system_catalog::NES.id,
            system_catalog::SNES.id,
            system_catalog::GBA.id,
        ]),
        #[cfg(not(mobile))]
        dat_missing: state.catalogs.open().any_dat_missing(),
        data_root: state.paths.data_root.to_string_lossy().into_owned(),
        data_folder_change_supported: !cfg!(mobile),
        scanning: lock(&state.scan_cancel).is_some(),
        artwork_fetching: lock(&state.artwork_cancel).is_some(),
        core_downloading: lock(&state.core_download).is_some(),
        active_game_id: lock(&state.session).as_ref().map(|s| s.game_id),
    })
}

#[tauri::command]
pub fn list_library_folders(state: State<'_, AppState>) -> CommandResult<Vec<LibraryFolder>> {
    Ok(storage_db::list_library_folders(&state.db())?)
}

/// Adds a folder picked in the OS dialog (validated: must exist, UTF-8 path).
#[tauri::command]
pub fn add_library_folder(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<LibraryFolder> {
    if !(cfg!(mobile) && crate::mobile_rom_uri::is_document_uri(&path))
        && !Path::new(&path).is_dir()
    {
        return Err(CommandError::invalid(format!("Folder not found: {path}")));
    }
    Ok(storage_db::add_library_folder(
        &state.db(),
        &path,
        unix_now(),
    )?)
}

/// Removes a folder: its games are hidden, play history is kept for a re-add.
#[tauri::command]
pub fn remove_library_folder(
    _app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<bool> {
    // The scan holds a snapshot of the folder list; removing one under it would make
    // its writes fail. Held for the removal so no scan starts in between.
    let scan = lock(&state.scan_cancel);
    if scan.is_some() {
        return Err(CommandError::new(
            "scan",
            "Wait for the scan to finish (or cancel it) before removing a folder.",
        ));
    }
    #[cfg(target_os = "ios")]
    let folder = storage_db::list_library_folders(&state.db())?
        .into_iter()
        .find(|folder| folder.id == id);
    let removed = storage_db::remove_library_folder(&mut state.db(), id)?;
    #[cfg(target_os = "ios")]
    if let Some(folder) = folder.filter(|_| removed) {
        crate::ios_rom_tree::forget(_app, folder.path);
    }
    Ok(removed)
}

/// Library list; cover/hero paths are absolute (ready for `convertFileSrc`).
#[tauri::command]
pub fn list_games(state: State<'_, AppState>, query: GameListQuery) -> CommandResult<Vec<Game>> {
    let games = storage_db::list_games(&state.db(), &query)?;
    let dir = &state.paths.artwork_dir;
    Ok(games
        .into_iter()
        .map(|g| with_absolute_art(g, dir))
        .collect())
}

#[tauri::command]
pub fn library_summary(state: State<'_, AppState>) -> CommandResult<LibrarySummary> {
    Ok(storage_db::library_summary(&state.db())?)
}

/// Check saved paths once on startup, outside the frequently refreshed setup state.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSetup {
    data_chosen: bool,
    unavailable: Vec<LibraryFolder>,
}

#[tauri::command]
pub async fn desktop_setup(state: State<'_, AppState>) -> CommandResult<DesktopSetup> {
    let folders = storage_db::list_library_folders(&state.db())?;
    let root = state.paths.data_root.clone();
    super::blocking::run_blocking(move || {
        if !folders.is_empty() {
            super::installer_handoff_commands::discard_rom_folder();
        }
        let chosen = ipc_protocol::data_location_file()
            .and_then(|file| ipc_protocol::read_data_location(&file));
        Ok(check_setup(&root, chosen.as_deref(), folders))
    })
    .await
}

fn check_setup(root: &Path, chosen: Option<&Path>, folders: Vec<LibraryFolder>) -> DesktopSetup {
    DesktopSetup {
        data_chosen: !folders.is_empty() || chosen == Some(root),
        unavailable: folders
            .into_iter()
            .filter(|f| std::fs::read_dir(&f.path).is_err())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registry_core_is_listed_and_none_is_required() {
        let empty = tempfile::Builder::new()
            .prefix("nostyra-no-cores-")
            .tempdir()
            .unwrap();
        let cores = core_setup_statuses(empty.path());
        assert_eq!(cores.len(), system_catalog::CORES.len());
        // Only downloaded cores: a dev build has the bundled ones beside the test exe.
        assert!(cores
            .iter()
            .filter(|core| !core.bundled)
            .all(|core| !core.installed));
        let own = cores
            .iter()
            .find(|core| core.id == system_catalog::NOSTYRA_SNES.id)
            .unwrap();
        assert!(own.bundled && own.experimental);
        let snes9x = cores.iter().find(|core| core.id == "snes9x").unwrap();
        assert!(!snes9x.bundled && !snes9x.experimental);
    }

    #[test]
    fn resume_setup_after_restart_and_only_reconnect_unavailable_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(!check_setup(root, None, vec![]).data_chosen);
        assert!(check_setup(root, Some(root), vec![]).data_chosen);
        let folder = |id, path: &Path| LibraryFolder {
            id,
            path: path.display().to_string(),
            added_at: 0,
        };
        let valid = check_setup(root, None, vec![folder(1, root)]);
        assert!(valid.data_chosen && valid.unavailable.is_empty());
        let mixed = check_setup(
            root,
            None,
            vec![folder(1, root), folder(2, &root.join("gone"))],
        );
        assert_eq!(mixed.unavailable.len(), 1);
        assert_eq!(mixed.unavailable[0].id, 2);
    }
}
