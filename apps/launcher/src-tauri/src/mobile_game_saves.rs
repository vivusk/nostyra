//! The in-game save files of one mobile session: which files the core's battery RAM and
//! clock belong to, copies before another core of the system touches them, loading, and
//! writing them together (`mobile_save_checkpoint`). The same rules as the desktop runner.
//! [`GameSaves`] takes bytes instead of the core, so all of it runs in desktop tests.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use ipc_protocol::{
    backup_before_core_switch, battery_save_source, core_uses_save_file, is_card_file_name,
    keep_superseded, RTC_FILE_NAME, SRAM_FILE_NAME,
};
use libretro_host::CoreSession;
use system_catalog::{ines_mapper, CoreSpec, SaveRamMirror, CORES, CORE_DEFAULTS};

use crate::cloud_unit_guard::uses_android_account_save_dir;
use crate::mobile_save_checkpoint::{
    checkpoint, clear_needs_resave, is_mirror_name, needs_resave, recover, SaveFile,
};

/// Bytes of an iNES header.
const HEADER_BYTES: u64 = 16;

/// Files that the core writes by itself, by name.
pub type CoreFiles = BTreeMap<String, Vec<u8>>;

/// The files that a core of ours writes by itself, with what they would hold now.
pub fn core_files(core: &mut CoreSession) -> CoreFiles {
    let files = core.own_save_files().into_iter();
    files.map(|(name, bytes)| (name, bytes.to_vec())).collect()
}

/// Everything that is saved, as last loaded or written.
#[derive(Default, PartialEq)]
struct Contents {
    save: Option<Vec<u8>>,
    clock: Option<Vec<u8>>,
    core_files: CoreFiles,
}

pub struct GameSaves {
    save_dir: PathBuf,
    journal_dir: PathBuf,
    core: &'static CoreSpec,
    /// File stem of the ROM the core gets: names a mirror that does not exist yet.
    rom_stem: String,
    /// The core's mirror rule, if it holds for this cartridge.
    mirror_rule: Option<SaveRamMirror>,
    /// Files that get the same bytes as the save file.
    mirrors: Vec<String>,
    /// Save files with other progress that has not been copied yet.
    superseded: Vec<String>,
    /// Some file still has other contents than the memory last loaded or written.
    out_of_step: bool,
    last: Contents,
    /// The last write did not succeed.
    failed: bool,
}

impl GameSaves {
    /// Call after `recover` and before the core is loaded: some cores read and write
    /// these files by themselves. `core`: `None` for a library outside the registry.
    /// `account`: the cloud owner of the session.
    pub fn prepare(
        save_dir: &Path,
        journal_dir: &Path,
        core: Option<&'static CoreSpec>,
        rom: &Path,
        account: Option<&str>,
    ) -> Self {
        let core = core.unwrap_or(&CORE_DEFAULTS);
        back_up(save_dir, core, account);
        let rom_stem = rom.file_stem().unwrap_or_default();
        Self {
            save_dir: save_dir.to_owned(),
            journal_dir: journal_dir.to_owned(),
            core,
            rom_stem: rom_stem.to_string_lossy().into_owned(),
            mirror_rule: mirror_rule(core, rom),
            mirrors: Vec::new(),
            superseded: Vec::new(),
            out_of_step: false,
            last: Contents::default(),
            failed: false,
        }
    }

    fn save_file(&self) -> &'static str {
        self.core.save_ram_file.unwrap_or(SRAM_FILE_NAME)
    }

    fn clock_file(&self) -> &'static str {
        self.core.rtc_file.unwrap_or(RTC_FILE_NAME)
    }

    /// Fills the core's battery RAM. An error (a save longer than the memory) must stop
    /// the game: it would overwrite the save with less.
    pub fn load_save(&mut self, region: &mut [u8]) -> Result<(), String> {
        if !self.load_mirrored(region) {
            load_region(&self.save_dir.join(self.save_file()), region)?;
        }
        self.last.save = Some(region.to_vec());
        Ok(())
    }

    /// Fills the core's clock memory.
    pub fn load_clock(&mut self, region: &mut [u8]) -> Result<(), String> {
        load_region(&self.save_dir.join(self.clock_file()), region)?;
        self.last.clock = Some(region.to_vec());
        Ok(())
    }

    /// Whether the core shows files that it writes by itself, second memory cards for
    /// example: then ask it for `CoreSession::own_save_files`.
    pub fn core_has_files(core: Option<&CoreSpec>) -> bool {
        core.is_some_and(|core| {
            let mut files = visible_files(core);
            files.next().is_some() || !core.card_file_endings.is_empty()
        })
    }

    /// The core has filled its memory from `files`, its own ones; each with that memory. One
    /// that is missing here, or that the core could not read, is never written here.
    pub fn core_loaded_its_files(&mut self, files: CoreFiles) {
        let is_visible = |name: &str| visible_files(self.core).any(|file| file == name);
        let is_known = |name: &str| is_visible(name) || is_card_file_name(name);
        let is_used = |name: &str, content: &[u8]| {
            is_known(name) && core_uses_save_file(&self.save_dir.join(name), content)
        };
        let files = files.into_iter();
        self.last.core_files = files
            .filter(|(name, content)| is_used(name, content))
            .collect();
    }

    /// Whether [`Self::flush`] takes files of the core.
    pub fn writes_core_files(&self) -> bool {
        !self.last.core_files.is_empty()
    }

    /// Whether the core's own file has to be written to hold `content`. The core writes it,
    /// too, and a loaded state can bring back what was written here before that: only the
    /// file itself tells.
    fn core_file_is_due(&self, name: &str, content: &[u8]) -> bool {
        match fs::read(self.save_dir.join(name)) {
            Ok(file) => file != content,
            // Only with something new: a game that never uses it gets no such file.
            Err(_) => self.last.core_files.get(name).map(Vec::as_slice) != Some(content),
        }
    }

    /// Loads the newest of the save file and its mirrors. `false`: this core, this
    /// cartridge or battery RAM of this size has no mirror.
    fn load_mirrored(&mut self, region: &mut [u8]) -> bool {
        let Some(SaveRamMirror::SizedSuffix { sizes, prefix, .. }) = self.mirror_rule else {
            return false;
        };
        let size = region.len();
        if !sizes.contains(&size) {
            return false;
        }
        let found = match battery_save_source(&self.save_dir, self.save_file(), prefix, size) {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "cannot look for the other core's save");
                return false;
            }
        };
        if let Some((_, bytes)) = &found.save {
            region.copy_from_slice(bytes); // exactly `size` bytes, or it is not chosen
        }
        let names = |paths: &[PathBuf]| -> Vec<String> {
            let names = paths.iter().filter_map(|path| path.file_name()?.to_str());
            names.map(str::to_owned).collect()
        };
        self.mirrors = names(&found.mirrors);
        // One the checkpoint refuses would keep the others from being written, too.
        self.mirrors.retain(|name| is_mirror_name(name));
        self.superseded = names(&found.superseded);
        self.out_of_step = found.out_of_step;
        // The other core looks for the name of the content it is given today, whatever
        // the mirrors of a renamed ROM are called.
        let named = format!("{}.{prefix}{size}", self.rom_stem);
        if !self.mirrors.contains(&named) && is_mirror_name(&named) {
            self.mirrors.push(named);
            self.out_of_step = found.save.is_some();
        }
        true
    }

    /// Writes the core's battery RAM, clock and own files if they changed. After an error the
    /// next call tries again. The core writes its own files, too, with the same contents.
    pub fn flush(
        &mut self,
        save: Option<Vec<u8>>,
        clock: Option<Vec<u8>>,
        mut core_files: CoreFiles,
    ) -> Result<(), String> {
        core_files.retain(|name, _| self.last.core_files.contains_key(name));
        let current = Contents {
            save,
            clock,
            core_files,
        };
        let mut files = current.core_files.iter();
        let is_due = self.out_of_step
            || self.failed
            || files.any(|(name, content)| self.core_file_is_due(name, content));
        if current == self.last && !is_due {
            return Ok(());
        }
        let written = self.write(&current);
        self.failed = written.is_err();
        written.map_err(|error| error.to_string())?;
        self.out_of_step = false;
        self.last = current;
        Ok(())
    }

    /// Superseded progress is copied before it is overwritten. A file whose copy fails is
    /// left out; the others are still written, and the error is returned.
    fn write(&mut self, contents: &Contents) -> io::Result<()> {
        let mut not_copied = None;
        let dir = &self.save_dir;
        self.superseded
            .retain(|name| match keep_superseded(&dir.join(name)) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    not_copied = Some(error);
                    true
                }
                _ => false,
            });
        let mut files = Vec::new();
        if let Some(bytes) = &contents.save {
            let names =
                std::iter::once(self.save_file()).chain(self.mirrors.iter().map(String::as_str));
            let names = names.filter(|name| !self.superseded.iter().any(|kept| kept == name));
            files.extend(names.map(|name| SaveFile::new(name, bytes)));
        }
        if let Some(bytes) = &contents.clock {
            files.push(SaveFile::new(self.clock_file(), bytes));
        }
        if !contents.core_files.is_empty() {
            // A failed checkpoint puts the old files back: before the look at them, not after.
            recover(&self.save_dir, &self.journal_dir)?;
            let core_files = contents.core_files.iter();
            let due = core_files.filter(|(name, bytes)| self.core_file_is_due(name, bytes));
            files.extend(due.map(|(name, bytes)| SaveFile::new(name, bytes)));
        }
        checkpoint(&self.save_dir, &self.journal_dir, &files)?;
        not_copied.map_or(Ok(()), Err)
    }

    /// Call when the core has been unloaded after a session without a failure. An
    /// interrupted checkpoint of another core asks for a new save (`needs-resave`), which
    /// a core that writes its save by itself never makes through [`Self::flush`]: the file
    /// it has just left is that save.
    pub fn closed(self) {
        if self.failed || !needs_resave(&self.journal_dir) || !self.core_saves_by_itself() {
            return;
        }
        if let Err(error) = clear_needs_resave(&self.journal_dir) {
            tracing::warn!(%error, "cannot clear the interrupted-save flag");
        }
    }

    /// Whether another core of the system uses a file for battery RAM that this one keeps
    /// without `SAVE_RAM`, and the file is there.
    fn core_saves_by_itself(&self) -> bool {
        if self.core.save_ram_file.is_some() || self.core.save_ram_mirror.is_some() {
            return false;
        }
        other_cores(self.core).any(|other| {
            let named = other
                .save_ram_file
                .is_some_and(|name| self.save_dir.join(name).is_file());
            named
                || other
                    .save_ram_mirror
                    .is_some_and(|rule| self.has_mirror(rule))
        })
    }

    fn has_mirror(&self, rule: SaveRamMirror) -> bool {
        let SaveRamMirror::SizedSuffix { sizes, prefix, .. } = rule;
        sizes.iter().any(|&size| {
            battery_save_source(&self.save_dir, SRAM_FILE_NAME, prefix, size)
                .is_ok_and(|found| !found.mirrors.is_empty())
        })
    }
}

/// The files with a fixed name that `core` shows, whatever system the game is for: it shows
/// only one of them.
fn visible_files(core: &CoreSpec) -> impl Iterator<Item = &'static str> {
    let other = core.other_visible_save_file.map(|(_, name)| name);
    core.visible_save_file.into_iter().chain(other)
}

/// Registry cores that share a system with `core`.
fn other_cores(core: &'static CoreSpec) -> impl Iterator<Item = &'static CoreSpec> {
    let shares = |other: &CoreSpec| other.systems.iter().any(|id| core.systems.contains(id));
    CORES
        .iter()
        .copied()
        .filter(move |other| other.id != core.id && shares(other))
}

/// The copies that are due before `core` plays (`backup_before_core_switch`). One that
/// fails does not stop the game: cores of one system write the same formats, and the next
/// start tries again.
fn back_up(save_dir: &Path, core: &'static CoreSpec, account: Option<&str>) {
    let mut systems = core.systems.iter();
    let own_folder = systems.any(|system| uses_android_account_save_dir(system));
    let account = account.filter(|_| !own_folder);
    let is_default = |core: &CoreSpec| {
        let mut systems = core.systems.iter();
        systems.any(|id| {
            system_catalog::standard_core_for_system(id).is_some_and(|def| def.id == core.id)
        })
    };
    let others: Vec<&str> = other_cores(core).map(|other| other.id).collect();
    let default = if is_default(core) {
        core.id
    } else if let Some(default) = other_cores(core).find(|other| is_default(other)) {
        default.id
    } else {
        return; // not a core of the registry
    };
    match backup_before_core_switch(save_dir, core.id, default, &others, account) {
        Ok(backup) if backup.copies.is_empty() => {}
        Ok(backup) => tracing::info!(copies = backup.copies.len(), "in-game save backed up"),
        Err(error) => tracing::error!(%error, "cannot back up the in-game save"),
    }
}

/// The mirror rule of `core` if it holds for the cartridge in `rom`. Without a readable
/// header the size of the battery RAM decides alone: better a mirror too many than
/// progress of the other core that is not found.
fn mirror_rule(core: &CoreSpec, rom: &Path) -> Option<SaveRamMirror> {
    let rule = core.save_ram_mirror?;
    let SaveRamMirror::SizedSuffix { mappers, .. } = rule;
    let mapper = read_header(rom)
        .ok()
        .and_then(|header| ines_mapper(&header));
    mapper
        .is_none_or(|mapper| mappers.contains(&mapper))
        .then_some(rule)
}

fn read_header(rom: &Path) -> io::Result<Vec<u8>> {
    let mut header = Vec::new();
    File::open(rom)?
        .take(HEADER_BYTES)
        .read_to_end(&mut header)?;
    Ok(header)
}

fn load_region(path: &Path, region: &mut [u8]) -> Result<(), String> {
    match fs::read(path) {
        Ok(saved) => {
            if saved.len() > region.len() {
                return Err(format!(
                    "save file is larger than core memory: {}",
                    path.display()
                ));
            }
            region[..saved.len()].copy_from_slice(&saved);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
#[path = "mobile_game_saves_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mobile_game_saves_resave_tests.rs"]
mod resave_tests;
