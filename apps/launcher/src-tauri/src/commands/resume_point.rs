//! Reads a game's resume point (`auto.*` of the core that plays it, written by the
//! runner on clean exits) and decides which warnings force a conscious Continue /
//! Start fresh choice.
//! File-only (no Tauri), so every case is tested against scratch folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ipc_protocol::{
    is_card_file_name, state_file_for, StateSidecar, StateSlotId, SIDECAR_FILE_EXT, STATE_FILE_EXT,
    THUMBNAIL_FILE_EXT,
};
use serde::Serialize;

use crate::commands::state_load_rule::StateLoadRule;

/// Why resuming may not be what the player wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResumeWarning {
    /// The in-game save the core loads changed since the resume point: in-game progress is newer.
    SramNewer,
    /// The soft-patch file next to the ROM changed (added, removed or edited).
    PatchChanged,
    /// The installed core's version differs from the one that saved.
    CoreVersionChanged,
    /// The runner would refuse this state (strict-version core saved by another
    /// version, or another disc / revision): Start fresh only.
    StateIncompatible,
}

/// A usable resume point: `auto.state` plus a readable sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumePoint {
    pub created_at: i64,
    /// Absolute `auto.png` path, if written.
    pub thumbnail_path: Option<String>,
    pub warnings: Vec<ResumeWarning>,
    /// Why it cannot be loaded (with [`ResumeWarning::StateIncompatible`]).
    pub incompatible_reason: Option<String>,
}

/// CRCs of the in-game saves the core would load now (`None`: there is no such file, or the
/// core has no second one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveCrcs {
    pub sram: Option<u32>,
    pub save_file: Option<u32>,
    /// Those of the resume point's memory cards that are there, by file name.
    pub card_files: BTreeMap<String, u32>,
}

/// The resume point in `saves_dir`, or `None` without `auto.state` or a valid
/// sidecar. Only a file of `rule`'s core counts.
/// `patch_crc32` = CRC of the patch file found for the ROM now (`None` = none);
/// `rule` = the core, its version (`None` = unknown) + strict / content rules.
pub fn read_resume_point(
    saves_dir: &Path,
    patch_crc32: Option<u32>,
    rule: &StateLoadRule,
) -> Option<ResumePoint> {
    let auto = |ext| state_file_for(saves_dir, rule.state_stem_prefix, StateSlotId::Auto, ext);
    if !auto(STATE_FILE_EXT).is_file() {
        return None;
    }
    let raw = std::fs::read(auto(SIDECAR_FILE_EXT)).ok()?;
    let sidecar: StateSidecar = serde_json::from_slice(&raw).ok()?;
    let crc32 = |file: PathBuf| Some(crc32fast::hash(&std::fs::read(file).ok()?));
    let save_file = rule.visible_save_file.map(|name| saves_dir.join(name));
    let saves = SaveCrcs {
        sram: rule.battery_save_file(saves_dir).and_then(crc32),
        save_file: save_file.and_then(crc32),
        card_files: (sidecar.card_files_crc32.keys())
            .filter(|name| rule.has_card_files && is_card_file_name(name))
            .filter_map(|name| Some((name.clone(), crc32(saves_dir.join(name))?)))
            .collect(),
    };
    let thumbnail = auto(THUMBNAIL_FILE_EXT);
    Some(ResumePoint {
        created_at: i64::try_from(sidecar.created_at).unwrap_or(i64::MAX),
        thumbnail_path: thumbnail
            .is_file()
            .then(|| thumbnail.to_string_lossy().into_owned()),
        warnings: resume_warnings(&sidecar, saves, patch_crc32, rule),
        incompatible_reason: rule.incompatible_reason(&sidecar),
    })
}

/// Warnings for `sidecar` given today's facts. No in-game save (the game never wrote
/// SRAM) or no recorded CRC → no `sram-newer`, for each of the files; an unknown core
/// version on either side → no `core-version-changed`; a strict-version core reports a
/// version change as `state-incompatible` instead (as does another core, disc or revision).
pub fn resume_warnings(
    sidecar: &StateSidecar,
    saves: SaveCrcs,
    patch_crc32: Option<u32>,
    rule: &StateLoadRule,
) -> Vec<ResumeWarning> {
    let mut warnings = Vec::new();
    let is_newer = |saved: Option<u32>, now: Option<u32>| {
        saved.zip(now).is_some_and(|(saved, now)| saved != now)
    };
    let mut cards = saves.card_files.iter();
    if is_newer(sidecar.sram_crc32, saves.sram)
        || is_newer(sidecar.save_file_crc32, saves.save_file)
        || cards
            .any(|(name, now)| is_newer(sidecar.card_files_crc32.get(name).copied(), Some(*now)))
    {
        warnings.push(ResumeWarning::SramNewer);
    }
    if sidecar.rom_patch_crc32 != patch_crc32 {
        warnings.push(ResumeWarning::PatchChanged);
    }
    let saved_version = Some(sidecar.core_version.as_str()).filter(|v| !v.is_empty());
    if let (Some(saved), Some(now)) = (saved_version, rule.installed_version.as_deref()) {
        if saved != now && !rule.strict_version && !rule.made_by_other_core(sidecar) {
            warnings.push(ResumeWarning::CoreVersionChanged);
        }
    }
    if rule.incompatible_reason(sidecar).is_some() {
        warnings.push(ResumeWarning::StateIncompatible);
    }
    warnings
}

/// CRC32 of the soft-patch chain the runner would apply to `rom` (`None` when there
/// is none or a patch cannot be read; the runner records the same).
pub fn current_patch_crc32(rom: &Path) -> Option<u32> {
    let patches = rom_patch::find_patches_for_rom(rom)
        .iter()
        .map(std::fs::read)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    rom_patch::patch_chain_crc32(&patches)
}

#[cfg(test)]
#[path = "resume_point_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "resume_point_web_files_tests.rs"]
mod web_files_tests;
