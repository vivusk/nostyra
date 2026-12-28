//! The launcher's copy of the runner's state refusal rule (`state_file_guard`),
//! so it never offers a state the runner would refuse: Continue is hidden and the slot
//! is marked when another core made the state, when the game's core has
//! `strict_state_version` and the state was saved by another installed version, or
//! when the state was made from another disc / revision sharing the save folder
//! (content tag, GameCube / Wii). Both sides use `ipc_protocol::state_incompatibility`
//! and `game_library::state_content_tag`.

use std::path::{Path, PathBuf};

use config_layers::core_layer_id;
use ipc_protocol::{battery_save_file, state_incompatibility, StateSidecar, SRAM_FILE_NAME};
use system_catalog::{CoreSpec, SaveRamMirror};

use crate::app_state::AppState;
use crate::command_error::CommandResult;
use crate::commands::core_resolution::core_version;
use crate::commands::game_data_target::GameDataTarget;

/// Which states a game has and what they are checked against (any core, lenient and
/// untagged by default).
#[derive(Debug, Clone, Default)]
pub struct StateLoadRule {
    /// `CoreSpec::id` of the core that plays the game (empty = unknown, not checked).
    pub core_id: &'static str,
    /// `CoreSpec::state_stem_prefix` of that core: only its own state files are seen.
    pub state_stem_prefix: &'static str,
    /// `CoreSpec::strict_state_version` of that core.
    pub strict_version: bool,
    /// Registry display name of that core ("Dolphin"), for the reason text.
    pub core_display_name: &'static str,
    /// The core's version on this device (`None` = unknown).
    pub installed_version: Option<String>,
    /// The game's content tag (`None` = untagged system).
    pub content_tag: Option<String>,
    /// `CoreSpec::save_ram_file` of that core (`None` = `save.srm`).
    pub save_ram_file: Option<&'static str>,
    /// `CoreSpec::visible_save_file_on` of that core for the game's system.
    pub visible_save_file: Option<&'static str>,
    /// That core keeps its memory cards in files of its own (`CoreSpec::card_file_endings`).
    pub has_card_files: bool,
    /// `CoreSpec::save_ram_mirror` of that core.
    pub save_ram_mirror: Option<SaveRamMirror>,
}

impl StateLoadRule {
    /// The rule for `target`: the core that plays it, that core's version and the
    /// content tag.
    pub fn for_game(state: &AppState, target: &GameDataTarget) -> CommandResult<Self> {
        let Some(core) = target.core(&state.paths.data_root) else {
            return Ok(Self::default());
        };
        let version = core_version(&state.db(), core)?;
        // Phones compare states with their game on their own (`mobile_state_slots`).
        let content_tag = system_catalog::system(&target.system)
            .filter(|_| !cfg!(mobile))
            .and_then(|system| game_library::state_content_tag(system, &target.rom_path));
        Ok(Self {
            visible_save_file: core.visible_save_file_on(&target.system),
            ..Self::for_core(core, version, content_tag)
        })
    }

    /// The rule for states loaded into `core`.
    pub fn for_core(
        core: &'static CoreSpec,
        installed_version: Option<String>,
        content_tag: Option<String>,
    ) -> Self {
        Self {
            core_id: core.id,
            state_stem_prefix: core.state_stem_prefix,
            strict_version: core.strict_state_version,
            core_display_name: core.display_name,
            installed_version,
            content_tag,
            save_ram_file: core.save_ram_file,
            visible_save_file: core.visible_save_file,
            has_card_files: !core.card_file_endings.is_empty(),
            save_ram_mirror: core.save_ram_mirror,
        }
    }

    /// The file in `saves_dir` that core loads the in-game save from, chosen as the
    /// runner does (`None`: it would start without one; the file may not exist).
    pub fn battery_save_file(&self, saves_dir: &Path) -> Option<PathBuf> {
        let name = self.save_ram_file.unwrap_or(SRAM_FILE_NAME);
        match self.save_ram_mirror {
            Some(SaveRamMirror::SizedSuffix { sizes, prefix, .. }) => {
                battery_save_file(saves_dir, name, prefix, sizes)
            }
            None => Some(saves_dir.join(name)),
        }
    }

    /// Whether another core made `sidecar`'s state (the runner compares the names).
    pub fn made_by_other_core(&self, sidecar: &StateSidecar) -> bool {
        !self.core_id.is_empty() && core_layer_id(&sidecar.core_name) != self.core_id
    }

    /// Why the runner would refuse `sidecar` ("Made by another Dolphin version"),
    /// or `None` when it may load.
    pub fn incompatible_reason(&self, sidecar: &StateSidecar) -> Option<String> {
        if self.made_by_other_core(sidecar) {
            return Some(match sidecar.core_name.as_str() {
                "" => "Made by another core".to_owned(),
                name => format!("Made by another core ({name})"),
            });
        }
        let why = state_incompatibility(
            sidecar,
            self.strict_version,
            self.installed_version.as_deref(),
            self.content_tag.as_deref(),
        )?;
        let reason = why.reason(self.core_display_name);
        let mut chars = reason.chars();
        Some(chars.next().map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sidecar(version: &str, tag: Option<&str>) -> StateSidecar {
        StateSidecar {
            core_name: "dolphin-emu".into(),
            core_version: version.into(),
            content_tag: tag.map(str::to_owned),
            ..StateSidecar::default()
        }
    }

    fn rule(strict: bool, version: Option<&str>, tag: Option<&str>) -> StateLoadRule {
        StateLoadRule {
            strict_version: strict,
            core_display_name: "Dolphin",
            installed_version: version.map(str::to_owned),
            content_tag: tag.map(str::to_owned),
            ..StateLoadRule::default()
        }
    }

    #[test]
    fn strict_version_mismatch_is_incompatible_lenient_or_unknown_is_not() {
        let saved = sidecar("2609", None);
        assert_eq!(
            rule(true, Some("2610"), None)
                .incompatible_reason(&saved)
                .as_deref(),
            Some("Made by another Dolphin version")
        );
        assert_eq!(
            rule(false, Some("2610"), None).incompatible_reason(&saved),
            None
        );
        assert_eq!(rule(true, None, None).incompatible_reason(&saved), None);
        assert_eq!(
            rule(true, Some("2609"), None).incompatible_reason(&saved),
            None
        );
    }

    #[test]
    fn other_disc_state_is_incompatible() {
        let disc2 = sidecar("1", Some("GALE01:1:0"));
        let disc1 = rule(true, Some("1"), Some("GALE01:0:0"));
        assert_eq!(
            disc1.incompatible_reason(&disc2).as_deref(),
            Some("Made from another disc or revision")
        );
        assert_eq!(disc1.incompatible_reason(&sidecar("1", None)), None);
        assert_eq!(StateLoadRule::default().incompatible_reason(&disc2), None);
    }

    #[test]
    fn state_of_another_core_is_incompatible() {
        let own = StateLoadRule::for_core(&system_catalog::NOSTYRA_SNES, None, None);
        let named = |name: &str| StateSidecar {
            core_name: name.into(),
            ..StateSidecar::default()
        };
        assert_eq!(own.incompatible_reason(&named("nostyra_snes")), None);
        assert_eq!(
            own.incompatible_reason(&named("Snes9x")).as_deref(),
            Some("Made by another core (Snes9x)")
        );
        assert_eq!(
            own.incompatible_reason(&named("")).as_deref(),
            Some("Made by another core")
        );
        // Every standard core reports a `library_name` that maps to its registry id.
        let snes = system_catalog::standard_core_for_system("snes").unwrap();
        let default = StateLoadRule::for_core(snes, None, None);
        assert_eq!(default.incompatible_reason(&named("Snes9x")), None);
        assert!(default
            .incompatible_reason(&named("nostyra_snes"))
            .is_some());
    }

    /// PS2 (M18): same serial, another executable CRC → `state-incompatible` too.
    #[test]
    fn ps2_state_from_another_revision_is_incompatible() {
        let rev1 = StateSidecar {
            core_name: "PCEE2".into(),
            core_version: "v2.9.138".into(),
            content_tag: Some("SLUS_203.12;1:0000BBBB".into()),
            ..StateSidecar::default()
        };
        let rev0 = StateLoadRule {
            strict_version: true,
            core_display_name: "PCEE2",
            installed_version: Some("v2.9.138".into()),
            content_tag: Some("SLUS_203.12;1:0000AAAA".into()),
            ..StateLoadRule::default()
        };
        assert_eq!(
            rev0.incompatible_reason(&rev1).as_deref(),
            Some("Made from another disc or revision")
        );
        let same = StateSidecar {
            content_tag: rev0.content_tag.clone(),
            ..rev1.clone()
        };
        assert_eq!(rev0.incompatible_reason(&same), None);
        let older = StateSidecar {
            core_version: "v2.9.100".into(),
            ..same
        };
        assert_eq!(
            rev0.incompatible_reason(&older).as_deref(),
            Some("Made by another PCEE2 version")
        );
    }
}
