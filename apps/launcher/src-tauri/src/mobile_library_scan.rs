//! Mobile document adapter for the library scanner.
use crate::{
    app_state::{unix_now, AppState},
    mobile_library_scan_core::{self, Document, DocumentProvider},
    mobile_rom_files::stage_file_up_to,
    mobile_staged_game::accepts_extension,
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::atomic::AtomicBool};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

#[derive(Serialize)]
struct ListArgs<'a> {
    uri: &'a str,
    extensions: Vec<&'static str>,
}
#[derive(Deserialize)]
struct Listing {
    files: Vec<Document>,
}
struct Provider<'a>(&'a PluginHandle<tauri::Wry>);
impl DocumentProvider for Provider<'_> {
    fn list(&self, uri: &str) -> Result<Vec<Document>, String> {
        let extensions = crate::mobile_platform_catalog::MOBILE_SYSTEMS
            .iter()
            .flat_map(|system| {
                system
                    .extensions
                    .iter()
                    .copied()
                    .filter(|ext| accepts_extension(system, ext))
            })
            .collect();
        let listing: Listing = self
            .0
            .run_mobile_plugin("listTree", ListArgs { uri, extensions })
            .map_err(|e| e.to_string())?;
        Ok(listing.files)
    }
    fn stage(&self, uri: &str, limit: u64) -> Result<PathBuf, String> {
        stage_file_up_to(self.0, uri, limit)
    }
}
pub fn scan(app: &AppHandle, state: &AppState, cancel: &AtomicBool) -> Result<(), String> {
    let plugin = app
        .try_state::<PluginHandle<tauri::Wry>>()
        .ok_or("Folder provider unavailable")?;
    let folders = storage_db::list_library_folders(&state.db()).map_err(|e| e.to_string())?;
    let outcome = mobile_library_scan_core::scan(
        &Provider(&plugin),
        &state.db,
        &folders,
        &state.catalogs,
        cancel,
        unix_now(),
    )?;
    if !outcome.relinked.is_empty() {
        let session = crate::app_state::lock(&state.session);
        crate::relinked_game_files::migrate_relinked_game_files(
            &state.paths.data_root,
            &state.db(),
            &outcome.relinked,
            session.as_ref().map(|active| active.game_id),
        );
    }
    if outcome.errors.is_empty() {
        Ok(())
    } else {
        Err(outcome.errors.join("\n"))
    }
}
