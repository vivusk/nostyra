//! Battery RAM kept in two files: `save.srm`, which phones and the web edition share,
//! and the mirror that the system's other core reads and writes by itself
//! (`CoreSpec::save_ram_mirror`: the EEPROM of a few NES games). Loads the newer one
//! (`ipc_protocol::battery_save_source`) and writes both. A save that lost is copied to
//! `<file>.before-import-older` before the first write, never at the load: a netplay
//! guest loads, but writes no file.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use config_layers::write_atomically;
use ipc_protocol::{battery_save_source, keep_superseded};
use system_catalog::{ines_mapper, CoreSpec, SaveRamMirror};

use crate::runner_data_paths::RunnerDataPaths;

/// Bytes of an iNES header.
const HEADER_BYTES: u64 = 16;

/// The mirror rule of `core` if it holds for the cartridge in `content`, of which the
/// core gets the soft-patched copy `patched` if there is one. Without a readable header
/// the size of the battery RAM decides alone: better a mirror too many than progress of
/// the other core that is not found.
pub fn rule_for(core: &CoreSpec, content: &Path, patched: Option<&[u8]>) -> Option<SaveRamMirror> {
    let rule = core.save_ram_mirror?;
    let SaveRamMirror::SizedSuffix { mappers, .. } = rule;
    let mapper = match patched {
        Some(bytes) => ines_mapper(bytes),
        None => read_header(content).and_then(|header| ines_mapper(&header)),
    };
    mapper
        .is_none_or(|mapper| mappers.contains(&mapper))
        .then_some(rule)
}

fn read_header(content: &Path) -> Option<Vec<u8>> {
    let mut header = Vec::new();
    let file = File::open(content).ok()?;
    file.take(HEADER_BYTES).read_to_end(&mut header).ok()?;
    Some(header)
}

pub struct MirroredSave {
    /// `save.srm` first, then every mirror.
    files: Vec<PathBuf>,
    /// Those of `files` with other progress that has not been copied yet.
    superseded: Vec<PathBuf>,
    /// Some file still has other contents than the memory last loaded or written.
    out_of_step: bool,
}

impl MirroredSave {
    /// Loads the game's save into `region`. `None`: this core, this cartridge or a
    /// battery RAM of this size has no mirror.
    pub fn load(paths: &RunnerDataPaths, region: &mut [u8]) -> Option<Self> {
        let SaveRamMirror::SizedSuffix { sizes, prefix, .. } = paths.save_ram_mirror?;
        let size = region.len();
        if !sizes.contains(&size) {
            return None;
        }
        let save_name = paths.sram_file.file_name()?.to_str()?;
        let found = match battery_save_source(&paths.saves_dir, save_name, prefix, size) {
            Ok(found) => found,
            Err(err) => {
                tracing::warn!(%err, "cannot look for the other core's save");
                return None;
            }
        };
        if found.mirrors.len() > 1 {
            tracing::warn!(files = ?found.mirrors, "several mirrors of the battery save");
        }
        if let Some((path, bytes)) = &found.save {
            region.copy_from_slice(bytes); // exactly `size` bytes, or it is not chosen
            tracing::info!(path = %path.display(), "battery save loaded");
        }
        for path in &found.superseded {
            tracing::warn!(path = %path.display(), "older or unusable battery save not loaded");
        }
        // The other core looks for the name of the content it is given today, whatever
        // the mirrors of a renamed ROM are called.
        let named = format!("{}.{prefix}{size}", paths.content_stem);
        let named = paths.saves_dir.join(named);
        let mut files = vec![paths.sram_file.clone()];
        files.extend(found.mirrors);
        let mut out_of_step = found.out_of_step;
        if !files.contains(&named) {
            files.push(named);
            out_of_step = found.save.is_some();
        }
        Some(Self {
            files,
            superseded: found.superseded,
            out_of_step,
        })
    }

    /// Whether the files have to be written although the memory has not changed.
    pub fn is_out_of_step(&self) -> bool {
        self.out_of_step
    }

    /// Writes `bytes` to all files. One that cannot be written, or whose superseded
    /// contents cannot be copied first, stays as it is and does not stop the others; the
    /// error is returned and the next write tries again.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut failed = None;
        for path in &self.files {
            if let Err(err) = write_one(path, bytes, &mut self.superseded) {
                failed = Some(err);
            }
        }
        self.out_of_step = failed.is_some();
        failed.map_or(Ok(()), Err)
    }
}

fn write_one(path: &Path, bytes: &[u8], superseded: &mut Vec<PathBuf>) -> io::Result<()> {
    if let Some(at) = superseded.iter().position(|kept| kept == path) {
        keep_superseded(path)?;
        superseded.remove(at);
    }
    write_atomically(path, bytes)
}

#[cfg(test)]
#[path = "save_ram_mirror_tests.rs"]
mod tests;
