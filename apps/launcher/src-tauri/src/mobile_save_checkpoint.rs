//! Transactional local checkpoint for a game's in-game save files.
//!
//! The journal belongs outside the synchronized game directory. A marker is made
//! durable only after the old versions of all files are preserved; it names them, so
//! recovery needs no core. Recovery is idempotent.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::{Duration, SystemTime};

use config_layers::write_atomically;
use ipc_protocol::{
    is_card_file_name, CONTENT_EEPROM_FILE_NAME, OWN_CLOCK_FILE_NAME, OWN_GAMECUBE_CARD_FILE_NAME,
    OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME, RTC_FILE_NAME, SECOND_CARD_FILE_NAME,
    SRAM_FILE_NAME,
};
use serde::{Deserialize, Serialize};

/// Files of a marker written by app versions that knew only these: one flag byte each.
const TWO_BYTE_MARKER_FILES: [&str; 2] = [SRAM_FILE_NAME, RTC_FILE_NAME];
/// Endings of the files that hold a second copy of battery RAM, named after the ROM
/// (`SaveRamMirror`).
const MIRROR_ENDINGS: [&str; 2] = [".eeprom128", ".eeprom256"];

/// New contents of one file in the save folder; `bytes: None` removes it.
#[derive(Debug, Clone, Copy)]
pub struct SaveFile<'a> {
    pub name: &'a str,
    pub bytes: Option<&'a [u8]>,
    /// File time to give it (milliseconds since 1970), when it is an older version put
    /// back: which of two copies of a save counts depends on it (`battery_save_source`).
    pub modified_ms: Option<u64>,
}

impl<'a> SaveFile<'a> {
    /// A save written now.
    pub fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            name,
            bytes: Some(bytes),
            modified_ms: None,
        }
    }
}

/// One file of the marker: how it was before the checkpoint.
#[derive(Debug, Serialize, Deserialize)]
struct Preserved {
    name: String,
    /// `false`: there was no such file.
    existed: bool,
    modified_ms: Option<u64>,
}

/// Whether `name` is a plain file name with one of [`MIRROR_ENDINGS`].
pub fn is_mirror_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '\0'])
        && MIRROR_ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// The marker is only trusted with names that a checkpoint writes: nothing in it may
/// lead to another file.
fn check_name(name: &str) -> io::Result<()> {
    let known = [
        SRAM_FILE_NAME,
        RTC_FILE_NAME,
        CONTENT_EEPROM_FILE_NAME,
        OWN_CLOCK_FILE_NAME,
        SECOND_CARD_FILE_NAME,
        OWN_GAMECUBE_CARD_FILE_NAME,
        OWN_WII_SAVES_FILE_NAME,
        OWN_PS2_CARD_FILE_NAME,
    ];
    if known.contains(&name) || is_mirror_name(name) || is_card_file_name(name) {
        Ok(())
    } else {
        Err(invalid_marker())
    }
}

fn invalid_marker() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid save checkpoint marker")
}

pub fn needs_resave(journal_dir: &Path) -> bool {
    journal_dir.join("needs-resave").exists()
}

/// Drops the "play and save again" flag once the save on disk is known to be whole.
/// Keeps it while a checkpoint still has to be recovered.
pub fn clear_needs_resave(journal_dir: &Path) -> io::Result<()> {
    let unfinished = |name| journal_dir.join(name).try_exists();
    if unfinished("pending")? || unfinished("committed")? || !needs_resave(journal_dir) {
        return Ok(());
    }
    fs::remove_file(journal_dir.join("needs-resave"))?;
    sync_dir(journal_dir)
}

/// Persist directory entries before advancing the checkpoint or account journal.
pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::File::open(path)?.sync_all()
    }
    // Windows host tests cannot flush a directory. Still check it is accessible.
    #[cfg(windows)]
    {
        fs::read_dir(path).map(drop)
    }
}

pub(super) fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// File time in milliseconds since 1970 (`None`: no such file, or no time to read).
pub(super) fn modified_ms(path: &Path) -> Option<u64> {
    let modified = fs::metadata(path).and_then(|meta| meta.modified()).ok()?;
    let age = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(age.as_millis()).ok()
}

/// Writes `bytes` with the file time `modified_ms`. A file system that refuses the time
/// must not keep the player from the save, so that is only logged.
fn put(target: &Path, bytes: &[u8], modified_ms: Option<u64>) -> io::Result<()> {
    write_atomically(target, bytes)?;
    let time =
        modified_ms.and_then(|ms| SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(ms)));
    if let Some(time) = time {
        let file = fs::OpenOptions::new().write(true).open(target)?;
        if let Err(error) = file.set_modified(time) {
            tracing::warn!(%error, "cannot restore the time of a save file");
        }
        file.sync_all()?;
    }
    Ok(())
}

fn remove_optional(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn parse_marker(marker: &[u8]) -> io::Result<Vec<Preserved>> {
    if marker.len() == TWO_BYTE_MARKER_FILES.len() && marker.iter().all(|flag| *flag <= 1) {
        let files = TWO_BYTE_MARKER_FILES.iter().zip(marker);
        return Ok(files
            .map(|(name, flag)| Preserved {
                name: (*name).to_owned(),
                existed: *flag == 1,
                modified_ms: None,
            })
            .collect());
    }
    let files: Vec<Preserved> = serde_json::from_slice(marker).map_err(|_| invalid_marker())?;
    files.iter().try_for_each(|file| check_name(&file.name))?;
    Ok(files)
}

/// Restores a checkpoint interrupted before its commit marker was removed.
/// Call before loading a core or starting a cloud sync for this game.
pub fn recover(save_dir: &Path, journal_dir: &Path) -> io::Result<bool> {
    if journal_dir.join("committed").exists() {
        for name in ["pending", "needs-resave", "committed"] {
            remove_optional(&journal_dir.join(name))?;
            sync_dir(journal_dir)?;
        }
        return Ok(false);
    }
    let marker = journal_dir.join("pending");
    let Some(bytes) = read_optional(&marker)? else {
        return Ok(false);
    };
    // Read everything first: a journal that is not whole must not touch the saves.
    let mut old = Vec::new();
    for file in parse_marker(&bytes)? {
        let kept = journal_dir.join(&file.name);
        let bytes = file.existed.then(|| fs::read(kept)).transpose()?;
        old.push((file, bytes));
    }
    write_atomically(&journal_dir.join("needs-resave"), b"1")?;
    sync_dir(journal_dir)?;
    fs::create_dir_all(save_dir)?;
    for (file, bytes) in &old {
        let target = save_dir.join(&file.name);
        match bytes {
            Some(bytes) => put(&target, bytes, file.modified_ms)?,
            None => remove_optional(&target)?,
        }
    }
    sync_dir(save_dir)?;
    fs::remove_file(marker)?;
    sync_dir(journal_dir)?;
    Ok(true)
}

/// Writes (or removes) `files` together; other files stay as they are. All previous
/// versions survive an interrupted write. The caller serializes access and retries if an
/// error is returned.
pub fn checkpoint(save_dir: &Path, journal_dir: &Path, files: &[SaveFile<'_>]) -> io::Result<()> {
    checkpoint_steps(save_dir, journal_dir, files, &mut |_, _| Ok(()))
}

/// [`checkpoint`], calling `step(what, file name)` after each step that a crash could
/// follow (the name is empty for steps of the whole set).
fn checkpoint_steps(
    save_dir: &Path,
    journal_dir: &Path,
    files: &[SaveFile<'_>],
    step: &mut impl FnMut(&str, &str) -> io::Result<()>,
) -> io::Result<()> {
    files.iter().try_for_each(|file| check_name(file.name))?;
    fs::create_dir_all(save_dir)?;
    fs::create_dir_all(journal_dir)?;
    recover(save_dir, journal_dir)?;
    write_atomically(&journal_dir.join("needs-resave"), b"1")?;
    sync_dir(journal_dir)?;
    let mut preserved = Vec::new();
    for file in files {
        let current = save_dir.join(file.name);
        let old = read_optional(&current)?;
        if let Some(bytes) = &old {
            write_atomically(&journal_dir.join(file.name), bytes)?;
            step("backup", file.name)?;
        }
        preserved.push(Preserved {
            name: file.name.to_owned(),
            existed: old.is_some(),
            modified_ms: modified_ms(&current),
        });
    }
    let marker = serde_json::to_vec(&preserved).map_err(io::Error::other)?;
    sync_dir(journal_dir)?;
    step("backup-sync", "")?;
    write_atomically(&journal_dir.join("pending"), &marker)?;
    step("marker-write", "")?;
    sync_dir(journal_dir)?;
    step("marker-sync", "")?;
    for file in files {
        let target = save_dir.join(file.name);
        match file.bytes {
            Some(bytes) => put(&target, bytes, file.modified_ms)?,
            None => remove_optional(&target)?,
        }
        step("write", file.name)?;
    }
    sync_dir(save_dir)?;
    step("save-sync", "")?;
    write_atomically(&journal_dir.join("committed"), b"1")?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("pending"))?;
    step("marker-remove", "")?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("needs-resave"))?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("committed"))?;
    sync_dir(journal_dir)?;
    step("commit-sync", "")
}

#[cfg(test)]
#[path = "mobile_save_checkpoint_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mobile_save_checkpoint_named_files_tests.rs"]
mod named_files_tests;
