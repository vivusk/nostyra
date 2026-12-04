//! Files owned by a library entry. A playlist owns its discs, and a cue or GDI
//! owns its tracks, when they are inside the library folder and no other row
//! uses them. Files outside the folder and references through symlinks stay put.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use disc_image::{
    is_cue_ext, is_gdi_ext, is_m3u_ext, playlist_entries, CueSheet, DiscError, GdiSheet,
};
use storage_db::{Connection, Game, GameFilesKey};
use system_catalog::SystemSpec;

use crate::command_error::{CommandError, CommandResult};

pub(super) struct RomFiles {
    primary: PathBuf,
    /// Original path for the dialog and canonical path for deletion.
    existing: Vec<(PathBuf, PathBuf)>,
}

impl RomFiles {
    pub(super) fn preview(&self) -> CommandResult<Vec<String>> {
        std::iter::once(&self.primary)
            .chain(
                self.existing
                    .iter()
                    .map(|(path, _)| path)
                    .filter(|path| *path != &self.primary),
            )
            .map(|path| {
                path.to_str().map(str::to_owned).ok_or_else(|| {
                    CommandError::invalid(format!(
                        "The ROM path cannot be displayed: {}.",
                        path.display()
                    ))
                })
            })
            .collect()
    }

    pub(super) fn delete(self, expected: &[String]) -> CommandResult<()> {
        let actual = self.preview()?;
        // Already deleted files can disappear from the plan on a retry. A new
        // path always needs a fresh confirmation.
        if actual.first() != expected.first() || actual.iter().any(|path| !expected.contains(path))
        {
            return Err(CommandError::invalid(
                "The ROM files changed. Reopen Delete game and check the updated list.",
            ));
        }
        for (path, canonical) in self.existing {
            remove_file_if_present(&canonical).map_err(|err| {
                CommandError::new(
                    "storage",
                    format!("Cannot delete {}: {err}", path.display()),
                )
            })?;
        }
        Ok(())
    }
}

pub(super) fn rom_paths(conn: &Connection, game: &Game) -> CommandResult<RomFiles> {
    let primary = PathBuf::from(&game.rom_path);
    let Some(canonical) = removable_file(&primary)? else {
        if fs::symlink_metadata(&primary).is_ok() {
            return Err(CommandError::invalid("The ROM path is a symbolic link."));
        }
        return Ok(RomFiles {
            primary,
            existing: Vec::new(),
        });
    };
    let folder = storage_db::list_library_folders(conn)?
        .into_iter()
        .find(|folder| Some(folder.id) == game.folder_id)
        .ok_or_else(|| CommandError::invalid("The ROM is outside a registered library folder."))?;
    let root = fs::canonicalize(&folder.path).map_err(|err| file_error(&primary, err))?;
    if !canonical.starts_with(&root) {
        return Err(CommandError::invalid(
            "The ROM is outside its registered library folder.",
        ));
    }

    let mut members = disc_members(
        &primary,
        system_catalog::system(&game.platform_id),
        |path| Ok(removable_file(path)?.filter(|path| path.starts_with(&root))),
    )?;
    let shared = shared_paths(conn, game.id)?;
    if shared.contains(&canonical) {
        return Err(CommandError::invalid(
            "Another game in the library uses this ROM file.",
        ));
    }
    let mut seen = HashSet::from([canonical.clone()]);
    members.retain(|(_, path)| !shared.contains(path) && seen.insert(path.clone()));
    members.push((primary.clone(), canonical));
    for (path, canonical) in &members {
        if game_library::is_rom_archive(path) {
            require_single_zip_entry(canonical)?;
            let systems = system_catalog::system(&game.platform_id)
                .into_iter()
                .collect::<Vec<_>>();
            if !matches!(
                game_library::scan_zip(canonical, &systems),
                game_library::ZipScan::Rom(_)
            ) {
                return Err(CommandError::invalid(format!(
                    "The ZIP no longer contains a supported ROM for this game: {}.",
                    path.display()
                )));
            }
        }
    }
    Ok(RomFiles {
        primary,
        existing: members,
    })
}

/// Remove only the game's immediate subfolder, and only while it is empty.
pub(super) fn remove_empty_rom_folder(conn: &Connection, game: &Game) -> CommandResult<()> {
    let Some(parent) = Path::new(&game.rom_path).parent() else {
        return Ok(());
    };
    if !fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_dir()) {
        return Ok(());
    }
    let folders = storage_db::list_library_folders(conn)?;
    let Some(root) = folders
        .iter()
        .find(|folder| Some(folder.id) == game.folder_id)
    else {
        return Ok(());
    };
    let (Ok(parent), Ok(root)) = (fs::canonicalize(parent), fs::canonicalize(&root.path)) else {
        return Ok(());
    };
    if !parent.starts_with(&root)
        || folders.iter().any(|folder| {
            fs::canonicalize(&folder.path).is_ok_and(|registered| registered == parent)
        })
    {
        return Ok(());
    }
    match fs::remove_dir(&parent) {
        Err(err)
            if !matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Err(CommandError::new(
                "storage",
                format!("Cannot delete folder {}: {err}", parent.display()),
            ))
        }
        _ => Ok(()),
    }
}

/// Resolve aliases for comparison without using an alias as a deletion target.
fn removable_file(path: &Path) -> CommandResult<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => fs::canonicalize(path)
            .map(Some)
            .map_err(|err| file_error(path, err)),
        Ok(meta) if meta.is_symlink() => Ok(None),
        Ok(_) => Err(CommandError::invalid(format!(
            "Expected a ROM file at {}.",
            path.display()
        ))),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(file_error(path, err)),
    }
}

fn shared_paths(conn: &Connection, game_id: i64) -> CommandResult<HashSet<PathBuf>> {
    let mut shared = HashSet::new();
    for GameFilesKey {
        game_id: other_id,
        rom_path,
        platform_id,
        ..
    } in storage_db::game_files_keys(conn, None)?
    {
        if other_id == game_id {
            continue;
        }
        let path = Path::new(&rom_path);
        if let Ok(canonical) = fs::canonicalize(path) {
            shared.insert(canonical);
            let members = disc_members(path, system_catalog::system(&platform_id), |member| {
                Ok(fs::canonicalize(member).ok())
            });
            match members {
                Ok(members) => shared.extend(members.into_iter().map(|(_, member)| member)),
                // An invalid sheet has no resolved references. An unreadable sheet
                // may still have valid references, so defer deletion in that case.
                Err(err) if err.kind == "invalid" => {}
                Err(err) => return Err(err),
            }
        }
    }
    Ok(shared)
}

/// Children come before their disc sheets so a failed delete leaves the sheets
/// available to find remaining files on a retry.
fn disc_members(
    path: &Path,
    system: Option<&SystemSpec>,
    resolve: impl Fn(&Path) -> CommandResult<Option<PathBuf>>,
) -> CommandResult<Vec<(PathBuf, PathBuf)>> {
    let mut files = Vec::new();
    if is_m3u_ext(extension(path)) {
        for disc in sheet_result(path, playlist_entries(path))? {
            if !system.is_some_and(|system| system.has_extension(extension(&disc))) {
                continue;
            }
            if let Some(canonical) = resolve(&disc)? {
                let tracks = track_paths(&disc)?;
                append_tracks(&mut files, tracks, &resolve)?;
                files.push((disc, canonical));
            }
        }
    } else {
        append_tracks(&mut files, track_paths(path)?, &resolve)?;
    }
    Ok(files)
}

fn track_paths(path: &Path) -> CommandResult<Vec<PathBuf>> {
    if is_cue_ext(extension(path)) {
        sheet_result(
            path,
            CueSheet::read(path).map(|cue| cue.referenced_paths(path)),
        )
    } else if is_gdi_ext(extension(path)) {
        sheet_result(
            path,
            GdiSheet::read(path).map(|gdi| gdi.referenced_paths(path)),
        )
    } else {
        Ok(Vec::new())
    }
}

fn append_tracks(
    files: &mut Vec<(PathBuf, PathBuf)>,
    tracks: Vec<PathBuf>,
    resolve: impl Fn(&Path) -> CommandResult<Option<PathBuf>>,
) -> CommandResult<()> {
    for track in tracks {
        if let Some(canonical) = resolve(&track)? {
            files.push((track, canonical));
        }
    }
    Ok(())
}

fn sheet_result<T: Default>(path: &Path, result: Result<T, DiscError>) -> CommandResult<T> {
    match result {
        Err(DiscError::Io(err)) if err.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(DiscError::Io(err)) => Err(file_error(path, err)),
        Err(err) => Err(CommandError::invalid(format!(
            "Cannot read {}: {err}",
            path.display()
        ))),
        Ok(value) => Ok(value),
    }
}

fn extension(path: &Path) -> &str {
    path.extension().and_then(|ext| ext.to_str()).unwrap_or("")
}

fn require_single_zip_entry(path: &Path) -> CommandResult<()> {
    let file = File::open(path).map_err(|err| file_error(path, err))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|err| file_error(path, err))?;
    let mut entries = 0;
    for index in 0..zip.len() {
        let entry = zip
            .by_index_raw(index)
            .map_err(|err| file_error(path, err))?;
        if !entry.is_dir() {
            entries += 1;
        }
        if entries > 1 {
            break;
        }
    }
    if entries != 1 {
        return Err(CommandError::invalid(format!(
            "Can't delete {}. Nostyra can only delete ZIP archives with one file inside.",
            path.display()
        )));
    }
    Ok(())
}

fn file_error(path: &Path, err: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "storage",
        format!("Cannot access {}: {err}", path.display()),
    )
}

pub(super) fn remove_file_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}
