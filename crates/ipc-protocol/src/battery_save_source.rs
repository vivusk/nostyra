//! Which file holds a game's newest in-game save when it is kept twice: in `save.srm`
//! (the only one the web edition writes and phones sync) and in a mirror
//! `<content>.<prefix><size>` that another core of the system reads and writes by
//! itself (`system_catalog::SaveRamMirror`). Neither side always wins: the newer file
//! does, and the other one is kept as `<file>.before-import-older` before it is
//! overwritten. File times are therefore data: whoever puts an older version of one of
//! these files back has to give it its old time, too.
//!
//! Shared by the runner (what to load and write) and the launcher (what to compare a
//! resume point with).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::atomic_file_copy::copy_atomically;

/// Added to the name of a save that lost against a newer one. Contains
/// `.before-import-`, which cloud sync leaves out.
const OLDER_SUFFIX: &str = ".before-import-older";

/// What [`battery_save_source`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatterySaveSource {
    /// The newest usable save and its contents; `None`: the game starts without one.
    pub save: Option<(PathBuf, Vec<u8>)>,
    /// Every mirror file of this size.
    pub mirrors: Vec<PathBuf>,
    /// Files with other contents that may be a player's progress (also ones that
    /// cannot be read): [`keep_superseded`] before overwriting them.
    pub superseded: Vec<PathBuf>,
    /// `save` is not in all of the files yet: write them even if the game changes
    /// nothing, or the other core and the other devices would not see it.
    pub out_of_step: bool,
}

struct Candidate {
    path: PathBuf,
    contents: io::Result<Vec<u8>>,
    modified: SystemTime,
}

impl Candidate {
    /// `None` when there is no such file.
    fn read(path: PathBuf) -> Option<Self> {
        let contents = match fs::read(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
            contents => contents,
        };
        let modified = fs::metadata(&path).and_then(|meta| meta.modified());
        Some(Self {
            path,
            contents,
            modified: modified.unwrap_or(SystemTime::UNIX_EPOCH),
        })
    }

    /// The contents if they are a save of `size` bytes.
    fn usable(&self, size: usize) -> Option<&[u8]> {
        let bytes = self.contents.as_deref().ok()?;
        (bytes.len() == size && !is_blank(bytes)).then_some(bytes)
    }
}

/// An erased chip, or memory nobody wrote: no progress in it.
fn is_blank(bytes: &[u8]) -> bool {
    [0x00, 0xFF]
        .iter()
        .any(|blank| bytes.iter().all(|byte| byte == blank))
}

/// Finds the save of a game with `size` bytes of battery RAM among
/// `<saves_dir>/<save_file_name>` and its mirrors. A file counts if it has exactly
/// `size` bytes and is not blank; of several the newest wins, and `save_file_name` when
/// the times are equal. `Err`: the folder cannot be listed.
pub fn battery_save_source(
    saves_dir: &Path,
    save_file_name: &str,
    prefix: &str,
    size: usize,
) -> io::Result<BatterySaveSource> {
    let mirrors = mirror_files(saves_dir, prefix, size)?;
    let save_file = Candidate::read(saves_dir.join(save_file_name));
    let has_save_file = save_file.is_some();
    // The save file first: `max_by_key` below keeps the last maximum.
    let files: Vec<Candidate> = save_file
        .into_iter()
        .chain(mirrors.iter().cloned().filter_map(Candidate::read))
        .collect();
    let save = files
        .iter()
        .rev()
        .filter_map(|file| Some((file, file.usable(size)?)))
        .max_by_key(|(file, _)| file.modified)
        .map(|(file, bytes)| (file.path.clone(), bytes.to_vec()));
    let chosen = save.as_ref().map(|(_, bytes)| bytes.as_slice());
    let differs = |file: &&Candidate| file.contents.as_deref().ok() != chosen;
    let superseded = files
        .iter()
        .filter(differs)
        .filter(|file| file.contents.as_deref().map_or(true, |b| !is_blank(b)))
        .map(|file| file.path.clone())
        .collect();
    let complete = has_save_file && !mirrors.is_empty() && !files.iter().any(|f| differs(&f));
    Ok(BatterySaveSource {
        out_of_step: save.is_some() && !complete,
        save,
        mirrors,
        superseded,
    })
}

/// The file whose contents a core with this mirror rule loads, for a caller that does
/// not know the size of the game's battery RAM: with a mirror on disk its name tells
/// the size, else it is the save file as for any other core. `None`: there are mirrors
/// but no save in any of the files.
pub fn battery_save_file(
    saves_dir: &Path,
    save_file_name: &str,
    prefix: &str,
    sizes: &[usize],
) -> Option<PathBuf> {
    let mut mirrored = false;
    for &size in sizes {
        // A folder that cannot be listed has no readable save file either.
        let Ok(source) = battery_save_source(saves_dir, save_file_name, prefix, size) else {
            continue;
        };
        if source.mirrors.is_empty() {
            continue;
        }
        mirrored = true;
        if let Some((path, _)) = source.save {
            return Some(path);
        }
    }
    (!mirrored).then(|| saves_dir.join(save_file_name))
}

/// Copies a superseded save to `<file>.before-import-older` (only the latest is kept).
pub fn keep_superseded(file: &Path) -> io::Result<()> {
    let mut kept = file.as_os_str().to_owned();
    kept.push(OLDER_SUFFIX);
    copy_atomically(file, Path::new(&kept))
}

/// Whether a core that keeps a save file by itself (`CoreSpec::visible_save_file`) uses the
/// one at `path`. `memory`: what the core holds right after its start. It leaves a file that
/// it cannot read as it is, and plays without it.
pub fn core_uses_save_file(path: &Path, memory: &[u8]) -> bool {
    match fs::read(path) {
        Ok(file) => file == memory,
        Err(err) => err.kind() == io::ErrorKind::NotFound,
    }
}

/// `*.<prefix><size>` in `saves_dir`, in name order. Hidden files are not saves (macOS
/// puts `._<name>` beside files on some disks).
fn mirror_files(saves_dir: &Path, prefix: &str, size: usize) -> io::Result<Vec<PathBuf>> {
    let ending = format!(".{prefix}{size}");
    let entries = match fs::read_dir(saves_dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().map(|name| name.to_string_lossy());
        if name.is_some_and(|name| name.ends_with(&ending) && !name.starts_with('.'))
            && path.is_file()
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
#[path = "battery_save_source_tests.rs"]
mod tests;
