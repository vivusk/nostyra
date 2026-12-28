//! Save-state files in the game's folder, per [`StateSlotId`] (`slotN` or the `auto`
//! resume point): `<stem>.state` (`retro_serialize` data, packed) plus a `<stem>.json`
//! sidecar identifying the core that wrote it (and the SRAM / patch CRCs the
//! launcher's resume warnings use), and an optional `<stem>.png` thumbnail
//! (`state_thumbnail_writer`; presence = thumbnail). Stems start with the core's
//! `CoreSpec.state_stem_prefix`, so two cores of one system never see each other's.
//!
//! Load policy (`state_file_guard`, all before the core sees a byte): different core
//! name → reject (state format is core-specific); different core version → warn and
//! try (states usually survive updates), reject for strict-version cores; another
//! disc / revision (content tag) → reject; length / CRC differ → "damaged". A core
//! without states this session (no hardware context, `states_available`) → refused
//! before any file is read. Hardcore (`HardcoreGate`) refuses every load first: this
//! is the one chokepoint of F3, the menu, `--load-state` and the resume point.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context};
// File names and the sidecar format are shared with the launcher (save-state list).
use ipc_protocol::{
    state_file_for, unpack_state, UnpackError, SIDECAR_FILE_EXT, STATE_FILE_EXT, THUMBNAIL_FILE_EXT,
};
pub use ipc_protocol::{StateSidecar, StateSlotId};
use libretro_host::{CoreSession, HostError};

use crate::hardcore_gate::{HardcoreGate, HardcoreLoadRefused};
use crate::runner_data_paths::RunnerDataPaths;
use crate::sram_persistence::{card_files_crc32, save_file_crc32, sidecar_crc32, SaveFileLength};
use crate::state_file_guard::{StateFileGuard, STATE_DAMAGED};
use crate::state_load_checks::{check_state_size, state_too_large, unserialize_or_restore};

#[path = "state_failure_status.rs"]
mod state_failure_status;
pub use state_failure_status::{failure_status, STATES_NEED_HW_CONTEXT};
#[path = "state_files.rs"]
mod state_files;
pub use state_files::StateFiles;

pub struct SaveStateSlots {
    dir: PathBuf,
    /// `state_stem_prefix` of the core: its own file names in `dir`.
    stem_prefix: &'static str,
    /// Largest state file read into memory (the core's `max_state_bytes`).
    max_state_bytes: u64,
    /// CRC of the soft-patch file found at start (sidecar `rom_patch_crc32`).
    rom_patch_crc32: Option<u32>,
    /// How the save file differs in length from the core's SRAM (sidecar `sram_crc32`).
    save_file_length: SaveFileLength,
    /// The core shows the save file it writes by itself and uses the one on disk (sidecar
    /// `save_file_crc32`).
    uses_save_file: bool,
    /// The core keeps its memory cards in files of its own (sidecar `card_files_crc32`).
    has_card_files: bool,
    guard: StateFileGuard,
    /// Achievement hardcore: loads refused while active (saving stays allowed).
    hardcore: HardcoreGate,
}

impl SaveStateSlots {
    /// Lenient, untagged slots (tests; the session uses [`Self::for_game`]).
    pub fn new(dir: PathBuf, max_state_bytes: u64, stem_prefix: &'static str) -> Self {
        Self {
            dir,
            stem_prefix,
            max_state_bytes,
            rom_patch_crc32: None,
            save_file_length: SaveFileLength::default(),
            uses_save_file: false,
            has_card_files: false,
            guard: StateFileGuard::default(),
            hardcore: HardcoreGate::default(),
        }
    }

    /// The game's slots with its core's state cap and guard (strict version, tag).
    pub fn for_game(paths: &RunnerDataPaths) -> Self {
        let core = paths.core;
        let dir = paths.states_dir.clone();
        Self {
            guard: StateFileGuard::new(core, paths.state_content_tag.clone()),
            has_card_files: !core.card_file_endings.is_empty(),
            ..Self::new(dir, core.max_state_bytes, core.state_stem_prefix)
        }
    }

    /// Records the session's soft-patch file CRC in every sidecar written from now on.
    pub fn set_rom_patch_crc32(&mut self, crc: Option<u32>) {
        self.rom_patch_crc32 = crc;
    }

    /// What the SRAM persistence knows of the save file now (after each load and flush).
    pub fn set_save_file_length(&mut self, length: SaveFileLength) {
        self.save_file_length = length;
    }

    /// Whether the core uses the save file that it writes by itself. One it cannot read stays
    /// as it is and never matches the memory: no CRC of it, or every Continue would warn.
    pub fn set_uses_save_file(&mut self, uses: bool) {
        self.uses_save_file = uses;
    }

    /// Shares the achievement session's hardcore state (loads refused while active).
    pub fn set_hardcore_gate(&mut self, gate: HardcoreGate) {
        self.hardcore = gate;
    }

    /// Whether loads are refused now (achievement hardcore).
    pub fn hardcore_active(&self) -> bool {
        self.hardcore.active()
    }

    /// (state file, sidecar file) for `id`.
    pub fn paths(&self, id: StateSlotId) -> (PathBuf, PathBuf) {
        (
            self.file(id, STATE_FILE_EXT),
            self.file(id, SIDECAR_FILE_EXT),
        )
    }

    /// Thumbnail file for `id` (written after the state, may be missing).
    pub fn thumbnail_path(&self, id: StateSlotId) -> PathBuf {
        self.file(id, THUMBNAIL_FILE_EXT)
    }

    fn file(&self, id: StateSlotId, ext: &str) -> PathBuf {
        state_file_for(&self.dir, self.stem_prefix, id, ext)
    }

    /// `created_at` of the slot's sidecar, when the slot holds a state.
    pub fn saved_at(&self, id: StateSlotId) -> Option<u64> {
        let (state, sidecar) = self.paths(id);
        if !state.exists() {
            return None;
        }
        let raw = std::fs::read(sidecar).ok()?;
        serde_json::from_slice::<StateSidecar>(&raw)
            .ok()
            .map(|sidecar| sidecar.created_at)
    }

    /// Writes `id`; `progress` = the achievement session's hex progress (sidecar).
    pub fn save(
        &self,
        session: &mut CoreSession,
        id: StateSlotId,
        progress: Option<String>,
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        let files = self.prepare(session, id, progress)?;
        let bytes = files.state_len();
        files.write()?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        tracing::info!(slot = %id, bytes, ms, "state saved");
        Ok(())
    }

    /// Serializes the core into the files of `id` without writing them (the
    /// periodic resume point writes them off the frame thread).
    pub fn prepare(
        &self,
        session: &mut CoreSession,
        id: StateSlotId,
        progress: Option<String>,
    ) -> anyhow::Result<StateFiles> {
        let state = session.serialize()?;
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut sidecar = StateSidecar {
            core_name: session.core_info().name.clone(),
            core_version: session.core_info().version.clone(),
            created_at,
            sram_crc32: sidecar_crc32(session, self.save_file_length),
            save_file_crc32: self
                .uses_save_file
                .then(|| save_file_crc32(session))
                .flatten(),
            card_files_crc32: match self.has_card_files {
                true => card_files_crc32(session),
                false => BTreeMap::new(),
            },
            rom_patch_crc32: self.rom_patch_crc32,
            achievements_progress: progress,
            ..StateSidecar::default()
        };
        self.guard.stamp(&mut sidecar, &state);
        let (state_path, sidecar_path) = self.paths(id);
        let sidecar = serde_json::to_vec_pretty(&sidecar)?;
        Ok(StateFiles::from_parts(
            (sidecar_path, sidecar),
            (state_path, state),
        ))
    }

    /// Loads `id`; returns the sidecar's achievement progress (`None`: the state was
    /// saved without one, so achievement progress resets).
    pub fn load(
        &self,
        session: &mut CoreSession,
        id: StateSlotId,
    ) -> anyhow::Result<Option<String>> {
        if self.hardcore_active() {
            return Err(HardcoreLoadRefused.into()); // no file read, no core call
        }
        let (state_path, sidecar_path) = self.paths(id);
        if !state_path.exists() {
            bail!("slot {id} is empty");
        }
        if !session.states_available() {
            return Err(HostError::StatesNeedHwContext.into()); // no file read, no core call
        }
        let raw = std::fs::read(&sidecar_path)
            .with_context(|| format!("missing state metadata {}", sidecar_path.display()))?;
        let sidecar: StateSidecar =
            serde_json::from_slice(&raw).context("corrupt state metadata")?;
        self.guard.check_sidecar(&sidecar, session.core_info())?;
        let len = std::fs::metadata(&state_path)?.len();
        check_state_size(id, len, self.max_state_bytes)?;
        let state = match unpack_state(std::fs::read(&state_path)?, self.max_state_bytes) {
            Ok(state) => state,
            Err(UnpackError::Damaged) => bail!("{STATE_DAMAGED} (cannot be unpacked)"),
            Err(UnpackError::TooLarge(size)) => {
                return Err(state_too_large(id, size, self.max_state_bytes))
            }
        };
        StateFileGuard::check_len(&sidecar, state.len() as u64)?;
        StateFileGuard::check_crc(&sidecar, &state)?;
        unserialize_or_restore(session, &state)
            .with_context(|| format!("core rejected state in slot {id}"))?;
        tracing::info!(slot = %id, "state loaded");
        Ok(sidecar.achievements_progress)
    }
}

#[cfg(test)]
#[path = "save_state_slots_tests.rs"]
mod tests;
