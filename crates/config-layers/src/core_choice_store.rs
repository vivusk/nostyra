//! The user's core choice per system: `<data>/config/core-choices/<system>.json`,
//! `{"core":"<core id>"}`. One file per system, so two devices that change different
//! systems never touch the same file. No file = never chosen (the default core plays);
//! going back to the default core writes its id, it does not delete the file.
//!
//! This module knows no system or core: the caller checks the id against the registry.
//! A file may come from another device or a newer version, so a readable id is
//! returned as it is and a damaged file is left alone.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::atomic_file_write::write_atomically;

/// Longest id accepted (system and core alike).
const MAX_ID_CHARS: usize = 64;
/// Longest file read: far above any real one.
const MAX_FILE_BYTES: u64 = 4 * 1024;

/// File content; unknown fields are ignored.
#[derive(Serialize, Deserialize)]
struct CoreChoiceFile {
    core: String,
}

/// The core id stored for `system_id`, or `None` when nothing was chosen or the file is
/// damaged (logged, never deleted). The id has a valid form but may name no known core.
pub fn read_core_choice(data_root: &Path, system_id: &str) -> Option<String> {
    if !is_valid_id(system_id) {
        return None;
    }
    let path = core_choice_path(data_root, system_id);
    match read_choice_file(&path) {
        Ok(core) => Some(core),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            tracing::warn!(file = %path.display(), %err, "core choice ignored");
            None
        }
    }
}

/// Stores `core_id` for `system_id` (atomic; creates the folder).
pub fn write_core_choice(data_root: &Path, system_id: &str, core_id: &str) -> io::Result<()> {
    if !is_valid_id(system_id) || !is_valid_id(core_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a valid system or core id",
        ));
    }
    let path = core_choice_path(data_root, system_id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec(&CoreChoiceFile {
        core: core_id.to_owned(),
    })?;
    write_atomically(&path, &json)
}

/// `system_id` has passed [`is_valid_id`]: it is a plain file name.
fn core_choice_path(data_root: &Path, system_id: &str) -> PathBuf {
    ipc_protocol::config_dir(data_root)
        .join("core-choices")
        .join(format!("{system_id}.json"))
}

fn read_choice_file(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_owned());
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("the file is too large"));
    }
    let choice: CoreChoiceFile = serde_json::from_slice(&bytes)?;
    if !is_valid_id(&choice.core) {
        return Err(invalid("not a valid core id"));
    }
    Ok(choice.core)
}

fn is_valid_id(id: &str) -> bool {
    (1..=MAX_ID_CHARS).contains(&id.len())
        && id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

#[cfg(test)]
#[path = "core_choice_store_tests.rs"]
mod tests;
