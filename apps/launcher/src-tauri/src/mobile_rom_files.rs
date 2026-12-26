//! Load ROMs and their sidecar patches through the selected Android document tree.

use crate::{
    mobile_library_scan_core::Document,
    mobile_staged_game::{GameFiles, ROM_LIMIT},
};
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

#[derive(Serialize)]
struct StageArgs<'a> {
    uri: &'a str,
    limit: u64,
}

#[derive(Deserialize)]
struct Staged {
    path: PathBuf,
}

#[derive(Deserialize)]
pub struct Siblings {
    name: String,
    files: Vec<Document>,
}

impl Siblings {
    pub fn files(&self) -> HashMap<&str, &Document> {
        self.files
            .iter()
            .map(|file| (file.name.as_str(), file))
            .collect()
    }

    pub fn extension(&self, system: &system_catalog::SystemSpec) -> Option<&'static str> {
        let extension = Path::new(&self.name).extension()?.to_str()?;
        system
            .extensions
            .iter()
            .copied()
            .find(|ext| ext.eq_ignore_ascii_case(extension))
    }
}

pub fn stage_file_up_to(
    plugin: &PluginHandle<Wry>,
    uri: &str,
    limit: u64,
) -> Result<PathBuf, String> {
    let staged: Staged = plugin
        .run_mobile_plugin("stageFile", StageArgs { uri, limit })
        .map_err(|error| error.to_string())?;
    Ok(staged.path)
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Opened {
    /// `None`: only a copy can be read at any place in it.
    fd: Option<std::os::fd::RawFd>,
    path: PathBuf,
}

/// The file itself instead of a copy, and an unused path in the folder of the copies.
#[cfg(target_os = "android")]
pub fn open_file(plugin: &PluginHandle<Wry>, uri: &str) -> Option<(fs::File, PathBuf)> {
    use std::os::fd::FromRawFd;
    let opened: Result<Opened, _> = plugin.run_mobile_plugin("openFile", UriArg { uri });
    let opened = opened.map_err(|error| tracing::warn!(%error, "cannot open the file in place"));
    let Opened { fd, path } = opened.ok()?;
    // SAFETY: the plugin has detached the descriptor and keeps no copy of the number.
    #[allow(unsafe_code)]
    let file = unsafe { fs::File::from_raw_fd(fd?) };
    Some((file, path))
}

/// Copies are clones on Apple's file system: they take neither time nor space.
#[cfg(not(target_os = "android"))]
pub fn open_file(_: &PluginHandle<Wry>, _: &str) -> Option<(fs::File, PathBuf)> {
    None
}

/// The files of a ROM folder, through the plugin.
pub struct FolderFiles<'a>(pub &'a PluginHandle<Wry>);

impl GameFiles for FolderFiles<'_> {
    fn copy(&self, uri: &str, limit: u64) -> Result<PathBuf, String> {
        stage_file_up_to(self.0, uri, limit)
    }

    fn open(&self, uri: &str) -> Option<(fs::File, PathBuf)> {
        open_file(self.0, uri)
    }
}

pub fn list_siblings(plugin: &PluginHandle<Wry>, uri: &str) -> Result<Siblings, String> {
    plugin
        .run_mobile_plugin("listRomSiblings", UriArg { uri })
        .map_err(|error| error.to_string())
}

/// Returns the patch notice and, if requested, the hash of the ROM before a successful patch.
pub fn apply_patches(
    plugin: &PluginHandle<Wry>,
    siblings: Result<Siblings, String>,
    rom: &Path,
    ra_console_id: Option<u32>,
) -> (Option<String>, Option<String>) {
    match siblings.and_then(|siblings| patch_staged_rom(plugin, &siblings, rom, ra_console_id)) {
        Ok((0, _)) => (None, None),
        Ok((1, hash)) => (Some("Applied 1 ROM patch.".into()), hash),
        Ok((count, hash)) => (Some(format!("Applied {count} ROM patches.")), hash),
        Err(error) => {
            tracing::warn!(%error, "Android patch chain failed; starting with the original ROM");
            (
                Some("ROM patch failed. Starting the original game.".into()),
                None,
            )
        }
    }
}

fn patch_staged_rom(
    plugin: &PluginHandle<Wry>,
    siblings: &Siblings,
    rom: &Path,
    ra_console_id: Option<u32>,
) -> Result<(usize, Option<String>), String> {
    let uris: HashMap<_, _> = siblings
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.uri.as_str()))
        .collect();
    let chain = rom_patch::find_patch_chain(Path::new(&siblings.name), |name| {
        uris.get(name.to_str()?).copied()
    });
    if chain.is_empty() {
        return Ok((0, None));
    }

    let mut image = fs::read(rom).map_err(|error| error.to_string())?;
    for (index, uri) in chain.iter().enumerate() {
        let path = stage_file_up_to(plugin, uri, ROM_LIMIT)?;
        let patch = fs::read(&path);
        let _ = fs::remove_file(path);
        let patch = patch.map_err(|error| error.to_string())?;
        (_, image) = rom_patch::apply_patch(&image, &patch)
            .map_err(|error| format!("Patch {}: {error}", index + 1))?;
    }

    // Keep the staged original available until the entire chain has succeeded.
    let original_hash = ra_console_id.and_then(|id| achievements::content_hash(id, rom, None));
    config_layers::write_atomically(rom, &image).map_err(|error| error.to_string())?;
    Ok((chain.len(), original_hash))
}
