//! Battery-backed cartridge memory: SRAM (`.srm`) and, for cores that keep it apart,
//! the cartridge clock (`rtc.bin`); the core's spec may name other files or a second
//! one (`runner_data_paths`, `save_ram_mirror`). Loaded right after `retro_load_game`,
//! written every 60 s if it changed (crash safety) and on exit. Writes are atomic;
//! loading writes nothing (netplay guests load, too).
//! [`sram_crc32`] fingerprints the live SRAM, [`sidecar_crc32`] the save file that
//! belongs to it, for state sidecars.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use config_layers::write_atomically;
use ipc_protocol::core_uses_save_file;
use libretro_host::CoreSession;

use crate::runner_data_paths::RunnerDataPaths;
use crate::save_ram_mirror::MirroredSave;

const FLUSH_INTERVAL: Duration = Duration::from_secs(60);

/// Which core memory a [`SramPersistence`] mirrors to its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryMemory {
    /// `RETRO_MEMORY_SAVE_RAM` → `save.srm`.
    SaveRam,
    /// `RETRO_MEMORY_RTC` → `rtc.bin` (e.g. mGBA's Game Boy MBC3 clock).
    Rtc,
}

impl BatteryMemory {
    fn region(self, session: &mut CoreSession) -> Option<&mut [u8]> {
        match self {
            Self::SaveRam => session.save_ram_mut(),
            Self::Rtc => session.rtc_mut(),
        }
    }
}

/// A save file of another length than the core's memory, as it was loaded. It stays as
/// it is until the memory changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizedSave {
    /// CRC32 of the whole memory right after the load.
    memory: u32,
    /// CRC32 of the file.
    file: u32,
}

pub struct SramPersistence {
    memory: BatteryMemory,
    path: PathBuf,
    /// Contents last written (or loaded); avoids rewriting unchanged memory.
    last_saved: Vec<u8>,
    last_check: Instant,
    /// The file is longer than the core's memory: keep it as `<file>.bak` before the
    /// first write trims it.
    trims_file: bool,
    /// Until the first write.
    resized: Option<ResizedSave>,
    /// Battery RAM that is kept in a second file, too.
    mirror: Option<MirroredSave>,
}

impl SramPersistence {
    /// Loads the game's battery RAM: from the newer of its two files when the core has
    /// a mirror for it, else from `save.srm` (or the file the core's spec names).
    pub fn load_save_ram(paths: &RunnerDataPaths, session: &mut CoreSession) -> Self {
        let path = paths.sram_file.clone();
        if let Some(region) = session.save_ram_mut() {
            if let Some(mirror) = MirroredSave::load(paths, region) {
                return Self {
                    memory: BatteryMemory::SaveRam,
                    path,
                    last_saved: region.to_vec(),
                    last_check: Instant::now(),
                    trims_file: false,
                    resized: None,
                    mirror: Some(mirror),
                };
            }
        }
        Self::load(BatteryMemory::SaveRam, path, session)
    }

    /// Loads `path` into the core's `memory` if both exist. The core's size is read
    /// again at every save, so a buffer that settles later (mGBA reports 128 KiB for a
    /// GBA game until the game first touches its save chip) is written at its final
    /// size. A shorter file loads into the start of the buffer as is; a longer one
    /// (e.g. from another core) loads its prefix and is kept as `<file>.bak` before the
    /// first save, which truncates it.
    pub fn load(memory: BatteryMemory, path: PathBuf, session: &mut CoreSession) -> Self {
        let mut last_saved = Vec::new();
        let mut trims_file = false;
        let mut resized = None;
        if let Some(region) = memory.region(session) {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    trims_file = copy_saved_into(region, &bytes);
                    resized = (bytes.len() != region.len()).then(|| ResizedSave {
                        memory: crc32fast::hash(region),
                        file: crc32fast::hash(&bytes),
                    });
                    if trims_file {
                        tracing::warn!(
                            file = bytes.len(),
                            core = region.len(),
                            ?memory,
                            "save file larger than the core's"
                        );
                    }
                    tracing::info!(path = %path.display(), file = bytes.len(), core = region.len(), "battery save loaded");
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => tracing::warn!(path = %path.display(), %err, "cannot read save file"),
            }
            last_saved = region.to_vec();
        }
        Self {
            memory,
            path,
            last_saved,
            last_check: Instant::now(),
            trims_file,
            resized,
            mirror: None,
        }
    }

    /// The loaded file, while it still has another length than the memory.
    pub fn resized_save(&self) -> Option<ResizedSave> {
        self.resized
    }

    /// Call every frame; flushes at most once per `FLUSH_INTERVAL`.
    pub fn flush_if_due(&mut self, session: &mut CoreSession) {
        if self.last_check.elapsed() >= FLUSH_INTERVAL {
            self.last_check = Instant::now();
            self.flush(session);
        }
    }

    /// Writes the memory at its current size if it changed since the last write, or if
    /// one of its two files is behind (always on exit).
    pub fn flush(&mut self, session: &mut CoreSession) {
        let Some(region) = self.memory.region(session) else {
            return;
        };
        let behind = self.mirror.as_ref().is_some_and(|m| m.is_out_of_step());
        if region == self.last_saved.as_slice() && !behind {
            return;
        }
        if std::mem::take(&mut self.trims_file) {
            keep_untrimmed(&self.path);
        }
        let written: io::Result<()> = match &mut self.mirror {
            Some(mirror) => mirror.write(region),
            None => write_atomically(&self.path, region),
        };
        match written {
            Ok(()) => {
                self.resized = None;
                self.last_saved.clear();
                self.last_saved.extend_from_slice(region);
                tracing::info!(path = %self.path.display(), "battery save written");
            }
            Err(err) => tracing::error!("{err:#}"),
        }
    }
}

/// Copies the file at `path` to `<path>.bak`.
fn keep_untrimmed(path: &std::path::Path) {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak");
    if let Err(err) = std::fs::copy(path, &backup) {
        tracing::warn!(path = ?backup, %err, "cannot back up save file");
    }
}

/// Copies a saved file into the core's buffer: all of it when it fits (a shorter file
/// fills the start, the rest keeps the core's contents), else its prefix. Returns
/// true when the file is longer than the buffer, i.e. the next save would truncate it
/// and the caller must back it up first.
fn copy_saved_into(region: &mut [u8], saved: &[u8]) -> bool {
    let n = saved.len().min(region.len());
    region[..n].copy_from_slice(&saved[..n]);
    saved.len() > region.len()
}

/// CRC32 of the core's SRAM as it is now (what the next flush writes), `None` when
/// the game has no SRAM.
pub fn sram_crc32(session: &mut CoreSession) -> Option<u32> {
    session.save_ram_mut().map(|sram| crc32fast::hash(sram))
}

/// CRC32 of the save file that belongs to the core's SRAM as it is now: what the next
/// flush writes, or the file as loaded (`resized`) if there is nothing to write.
/// Recorded in state sidecars so the launcher, which hashes the file, can spot a save
/// newer than a resume point.
pub fn sidecar_crc32(session: &mut CoreSession, resized: Option<ResizedSave>) -> Option<u32> {
    let memory = sram_crc32(session)?;
    let unchanged = resized.filter(|save| save.memory == memory);
    Some(unchanged.map_or(memory, |save| save.file))
}

/// CRC32 of the save file that the core writes by itself, as it would write it now. Only for
/// cores that show it (`CoreSpec::visible_save_file`).
pub fn save_file_crc32(session: &mut CoreSession) -> Option<u32> {
    session.save_file().map(crc32fast::hash)
}

/// Whether the core uses the save file that it writes by itself; call right after the load.
/// `false` for cores that do not show it.
pub fn uses_save_file(paths: &RunnerDataPaths, session: &mut CoreSession) -> bool {
    let name = paths.core.visible_save_file;
    let memory = name.and_then(|_| session.save_file());
    name.zip(memory)
        .is_some_and(|(name, memory)| core_uses_save_file(&paths.saves_dir.join(name), memory))
}

#[cfg(test)]
#[path = "sram_persistence_tests.rs"]
mod tests;
