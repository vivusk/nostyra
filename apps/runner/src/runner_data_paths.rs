//! Where the runner keeps per-game data: one folder per game, named after the
//! ROM plus its content id, so users can find (and back up) everything for a game
//! in one place and renaming or moving a ROM keeps its saves.
//!
//! Layout: `<data>/saves/<system>/<rom key> [<content id>]/` holding `save.srm`,
//! `slotN.*` / `auto.*` state files; `<data>/system/` (BIOS / core system files).
//! The names and folder layout come from `ipc_protocol` so the launcher computes
//! the same paths. The loaded core's spec may name another file for the battery RAM or
//! the clock.

use std::path::{Path, PathBuf};

use anyhow::Context;
use system_catalog::{CoreSpec, SaveRamMirror, SystemSpec};

use crate::save_ram_mirror;

#[derive(Clone, Debug)]
pub struct RunnerDataPaths {
    /// `--data-dir` or the OS per-user data root (config layers live below it).
    pub data_root: PathBuf,
    /// Where `--ipc` sessions leave their play-time record for the launcher
    /// (created on write, only when a session started).
    pub pending_sessions_dir: PathBuf,
    pub system_dir: PathBuf,
    /// Core's save directory (`GET_SAVE_DIRECTORY`): the game's own folder.
    pub saves_dir: PathBuf,
    /// Battery RAM: `save.srm`, or the core's `CoreSpec::save_ram_file`.
    pub sram_file: PathBuf,
    /// Cartridge clock beside the SRAM: `rtc.bin`, or the core's `CoreSpec::rtc_file`;
    /// only games with a core RTC use it.
    pub rtc_file: PathBuf,
    /// The core's `CoreSpec::save_ram_mirror`, if it holds for this cartridge.
    pub save_ram_mirror: Option<SaveRamMirror>,
    /// Same folder as `saves_dir`; state slots live next to the SRAM.
    pub states_dir: PathBuf,
    /// `<data>/temp/staged-content/<pid>/`: content staged for a core that loads by
    /// path (created only when used, removed with the session).
    pub staging_dir: PathBuf,
    /// File-name-safe ROM name (window title, readable part of the folder name).
    pub rom_name: String,
    /// File name without extension of the content the core is given (the ROM, or what
    /// was unpacked from its ZIP): cores name files of their own after it.
    pub content_stem: String,
    /// The game's content sha1 (`--content-sha1` or hashed): save folder and game
    /// config layer id.
    pub content_sha1: String,
    /// The game's system: saves subfolder and `config/system/<id>.toml` layer.
    pub system: &'static SystemSpec,
    /// The core that plays the game: state rules and state file names.
    pub core: &'static CoreSpec,
    /// Disc / revision the session's states are tagged with (GameCube / Wii only).
    pub state_content_tag: Option<String>,
}

impl RunnerDataPaths {
    /// Resolves paths under `data_dir` (or the OS per-user data dir) and creates them.
    /// `content_sha1`: the launcher's `--content-sha1`; `None` hashes the ROM.
    pub fn resolve(
        data_dir: Option<&Path>,
        rom: &Path,
        (system, core): (&'static SystemSpec, &'static CoreSpec),
        content_sha1: Option<&str>,
    ) -> anyhow::Result<Self> {
        // Same root as the launcher (chosen folder, else default): both call
        // ipc_protocol::data_root.
        let root = match data_dir {
            Some(dir) => dir.to_path_buf(),
            None => {
                ipc_protocol::data_root().context("cannot determine the user data directory")?
            }
        };
        let content_sha1 = match content_sha1 {
            Some(sha1) => sha1.to_string(),
            None => game_library::game_content_sha1(rom, system)
                .map_err(|err| anyhow::anyhow!("cannot read {}: {err}", rom.display()))?,
        };
        let game_dir = ipc_protocol::saves_dir_for_game(&root, system.id, rom, &content_sha1);
        let paths = Self {
            pending_sessions_dir: ipc_protocol::pending_sessions_dir(&root),
            system_dir: ipc_protocol::system_dir(&root),
            sram_file: game_dir.join(core.save_ram_file.unwrap_or(ipc_protocol::SRAM_FILE_NAME)),
            rtc_file: game_dir.join(core.rtc_file.unwrap_or(ipc_protocol::RTC_FILE_NAME)),
            save_ram_mirror: save_ram_mirror::rule_for(core, rom, None),
            states_dir: game_dir.clone(),
            staging_dir: ipc_protocol::staged_content_dir(&root)
                .join(std::process::id().to_string()),
            saves_dir: game_dir,
            rom_name: ipc_protocol::rom_key(rom),
            content_stem: file_stem(rom),
            content_sha1,
            data_root: root,
            system,
            core,
            state_content_tag: game_library::state_content_tag(system, rom),
        };
        for dir in [&paths.system_dir, &paths.saves_dir] {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        // Leftovers of a web edition write cut short (closed tab) in the shared folder.
        let swaps = ipc_protocol::remove_stale_browser_swap_files(
            &paths.saves_dir,
            ipc_protocol::STALE_BROWSER_SWAP_AGE,
        );
        if swaps > 0 {
            tracing::info!(count = swaps, "stale browser swap files removed");
        }
        Ok(paths)
    }

    /// The core is given `content` instead of the ROM itself, or its soft-patched copy
    /// `patched` (which may be for another board).
    pub fn with_content(mut self, content: &Path, patched: Option<&[u8]>) -> Self {
        self.save_ram_mirror = save_ram_mirror::rule_for(self.core, content, patched);
        self.content_stem = file_stem(content);
        self
    }
}

fn file_stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "runner_data_paths_tests.rs"]
mod tests;
