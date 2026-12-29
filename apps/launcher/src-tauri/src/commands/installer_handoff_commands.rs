//! The ROM folder chosen in the Windows installer. The installer leaves its path in a
//! file, because it does not write the library database; the first-run setup takes it
//! once and adds the folder as if the user had picked it there.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::command_error::CommandResult;

/// Also named in `windows-installer/nostyra-installer-hooks.nsh`; both must match.
const INSTALLER_ROM_FOLDER_FILE: &str = "installer-rom-folder.txt";

/// The folder chosen in the installer, once: the file is gone afterwards, whether or not
/// the folder can be used.
#[tauri::command]
pub async fn take_installer_rom_folder() -> CommandResult<Option<String>> {
    if cfg!(mobile) {
        return Ok(None);
    }
    super::blocking::run_blocking(|| Ok(handoff_file().and_then(|file| take_rom_folder(&file))))
        .await
}

/// Beside the installer's `data-location.txt`. `None` in a portable copy, which never
/// reads the user's AppData.
fn handoff_file() -> Option<PathBuf> {
    if ipc_protocol::portable_dir().is_some() {
        return None;
    }
    Some(ipc_protocol::data_location_file()?.with_file_name(INSTALLER_ROM_FOLDER_FILE))
}

/// Drops the choice when the library already has ROM folders: the setup does not ask for
/// one then, and must not add the old choice if the user removes the last folder later.
pub(super) fn discard_rom_folder() {
    if let Some(file) = handoff_file() {
        delete(&file);
    }
}

/// Whether the file was there and is gone now.
fn delete(file: &Path) -> bool {
    match std::fs::remove_file(file) {
        Ok(()) => true,
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(err) => {
            tracing::warn!("cannot delete the installer's ROM folder file, ignoring it: {err}");
            false
        }
    }
}

fn take_rom_folder(file: &Path) -> Option<String> {
    let folder = ipc_protocol::read_data_location(file);
    // Deleted before the folder is used, so that a folder that fails is not tried again
    // at every start.
    if !delete(file) {
        return None;
    }
    let folder = folder
        .filter(|folder| folder.is_dir())
        .and_then(|folder| folder.into_os_string().into_string().ok());
    if folder.is_none() {
        tracing::warn!("the ROM folder chosen in the installer cannot be used");
    }
    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes `content` as the installer's file; the file must be gone afterwards.
    fn take(dir: &Path, content: &[u8]) -> Option<String> {
        let file = dir.join(INSTALLER_ROM_FOLDER_FILE);
        std::fs::write(&file, content).unwrap();
        let taken = take_rom_folder(&file);
        assert!(!file.exists());
        taken
    }

    #[test]
    fn a_folder_is_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        let roms = dir.path().join("Trò chơi của tôi");
        std::fs::create_dir(&roms).unwrap();
        // As the installer writes it: only the path, no newline, no BOM.
        let path = roms.to_str().unwrap();
        assert_eq!(take(dir.path(), path.as_bytes()).as_deref(), Some(path));
        assert_eq!(
            take_rom_folder(&dir.path().join(INSTALLER_ROM_FOLDER_FILE)),
            None
        );
    }

    #[test]
    fn a_path_that_is_no_folder_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        assert_eq!(take(dir.path(), gone.to_str().unwrap().as_bytes()), None);
        let game = dir.path().join("game.sfc");
        std::fs::write(&game, b"rom").unwrap();
        assert_eq!(take(dir.path(), game.to_str().unwrap().as_bytes()), None);
    }

    #[test]
    fn a_blank_or_broken_file_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(take(dir.path(), b""), None);
        assert_eq!(take(dir.path(), b" \r\n"), None);
        assert_eq!(take(dir.path(), b"C:\\\xff\xfe"), None);
    }
}
