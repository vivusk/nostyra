//! Load ROMs and their sidecar patches through the selected Android document tree.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};
use tauri::{plugin::PluginHandle, Wry};

#[derive(Serialize)]
struct UriArg<'a> {
    uri: &'a str,
}

#[derive(Deserialize)]
struct Staged {
    path: PathBuf,
}

#[derive(Deserialize)]
struct Siblings {
    name: String,
    files: Vec<Document>,
}

#[derive(Deserialize)]
struct Document {
    name: String,
    uri: String,
}

pub fn stage_file(plugin: &PluginHandle<Wry>, uri: &str) -> Result<PathBuf, String> {
    let staged: Staged = plugin
        .run_mobile_plugin("stageFile", UriArg { uri })
        .map_err(|error| error.to_string())?;
    Ok(staged.path)
}

pub fn apply_patches(plugin: &PluginHandle<Wry>, uri: &str, rom: &Path) -> Option<String> {
    match patch_staged_rom(plugin, uri, rom) {
        Ok(0) => None,
        Ok(1) => Some("Applied 1 ROM patch.".into()),
        Ok(count) => Some(format!("Applied {count} ROM patches.")),
        Err(error) => {
            tracing::warn!(%error, "Android patch chain failed; starting with the original ROM");
            Some("ROM patch failed. Starting the original game.".into())
        }
    }
}

fn patch_staged_rom(plugin: &PluginHandle<Wry>, uri: &str, rom: &Path) -> Result<usize, String> {
    let siblings: Siblings = plugin
        .run_mobile_plugin("listRomSiblings", UriArg { uri })
        .map_err(|error| error.to_string())?;
    let uris: HashMap<_, _> = siblings
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.uri.as_str()))
        .collect();
    let chain = rom_patch::find_patch_chain(Path::new(&siblings.name), |name| {
        uris.get(name.to_str()?).copied()
    });
    if chain.is_empty() {
        return Ok(0);
    }

    let mut image = fs::read(rom).map_err(|error| error.to_string())?;
    for (index, uri) in chain.iter().enumerate() {
        let path = stage_file(plugin, uri)?;
        let patch = fs::read(&path);
        let _ = fs::remove_file(path);
        let patch = patch.map_err(|error| error.to_string())?;
        (_, image) = rom_patch::apply_patch(&image, &patch)
            .map_err(|error| format!("Patch {}: {error}", index + 1))?;
    }

    // Keep the staged original available until the entire chain has succeeded.
    config_layers::write_atomically(rom, &image).map_err(|error| error.to_string())?;
    Ok(chain.len())
}
