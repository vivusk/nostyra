//! Android SAF adapter for the cartridge library scanner.
use crate::{
    android_library_scan_core::{self, Document, DocumentProvider},
    app_state::{unix_now, AppState},
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::atomic::AtomicBool};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

#[derive(Serialize)]
struct UriArg<'a> {
    uri: &'a str,
}
#[derive(Deserialize)]
struct Listing {
    files: Vec<Document>,
}
#[derive(Deserialize)]
struct Staged {
    path: String,
}
struct Provider<'a>(&'a PluginHandle<tauri::Wry>);
impl DocumentProvider for Provider<'_> {
    fn list(&self, uri: &str) -> Result<Vec<Document>, String> {
        let listing: Listing = self
            .0
            .run_mobile_plugin("listTree", UriArg { uri })
            .map_err(|e| e.to_string())?;
        Ok(listing.files)
    }
    fn stage(&self, uri: &str) -> Result<PathBuf, String> {
        let staged: Staged = self
            .0
            .run_mobile_plugin("stageFile", UriArg { uri })
            .map_err(|e| e.to_string())?;
        Ok(staged.path.into())
    }
}
pub fn scan(app: &AppHandle, state: &AppState, cancel: &AtomicBool) -> Result<(), String> {
    let plugin = app.state::<PluginHandle<tauri::Wry>>();
    let folders = storage_db::list_library_folders(&state.db()).map_err(|e| e.to_string())?;
    let outcome = android_library_scan_core::scan(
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
