//! Where one game's per-game data lives, resolved exactly like the runner does:
//! config layers (system = the game's platform, core layer id from the core that
//! plays it) and the save folder (`<rom key> [<content id>]` from the stored ROM path
//! and sha1). Shared by the gameplay-config and save-state commands.

use std::path::{Path, PathBuf};

use config_layers::{
    core_layer_id, resolve_game_config_with_warnings, ConfigLayerPaths, GameRules, ResolvedConfig,
};
use system_catalog::CoreSpec;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::core_resolution::chosen_core_for_platform;
use crate::commands::system_catalog_commands::pad_actions_of_edition;
use crate::content_hashing::ensure_identified;

/// The stored facts about a game that its data paths depend on.
#[derive(Debug, Clone)]
pub struct GameDataTarget {
    /// Platform id: config `system/<id>.toml` and the saves subfolder.
    pub system: String,
    /// `games.rom_path` exactly as passed to the runner's `--rom`.
    pub rom_path: PathBuf,
    /// `games.sha1`: the content id in the save folder / game config names.
    pub content_sha1: String,
    /// ROM not found on the last scan.
    pub missing: bool,
}

impl GameDataTarget {
    /// Looks the game up; `invalid` when the id is unknown. Until the game has been read
    /// whole it has no saves and settings of its own (`content_hashing`).
    pub fn load(state: &AppState, game_id: i64) -> CommandResult<Self> {
        let game = storage_db::get_game(&state.db(), game_id)?
            .ok_or_else(|| CommandError::invalid("This game is no longer in the library."))?;
        Ok(Self::from_game(&game))
    }

    /// [`Self::load`] for whoever writes the game's own files or syncs them: a game that was
    /// listed before it was read is read first, which can take minutes. Hold no lock.
    pub fn load_identified(state: &AppState, game_id: i64) -> CommandResult<Self> {
        if !ensure_identified(state, game_id)? {
            return Err(CommandError::invalid("Reading the game was cancelled."));
        }
        Self::load(state, game_id)
    }

    /// The facts of an already loaded game row (Play).
    pub fn from_game(game: &storage_db::Game) -> Self {
        Self {
            system: game.platform_id.clone(),
            rom_path: game.rom_path.clone().into(),
            content_sha1: game.sha1.clone(),
            missing: game.missing,
        }
    }

    /// The core that plays this game now (`None` for a platform outside the registry).
    pub fn core(&self, data_root: &Path) -> Option<&'static CoreSpec> {
        chosen_core_for_platform(data_root, &self.system)
            .ok()
            .map(|resolution| resolution.core)
    }

    /// The four config layers the runner would read for this game. The core layer
    /// id comes from the registry core that plays the game: the DB does not record
    /// the core's `library_name`, and the registry keeps `CoreSpec.id ==
    /// core_layer_id(library_name)` (e.g. "Snes9x" → `snes9x`, "Mesen" → `mesen`).
    pub fn config_layers(&self, data_root: &Path) -> ConfigLayerPaths {
        let core_id = self.core(data_root).map_or("unknown", |c| c.id);
        ConfigLayerPaths::new(
            data_root,
            &self.system,
            &core_layer_id(core_id),
            &self.rom_path,
            &self.content_sha1,
        )
    }

    /// The typed effective config plus the binding-conflict warnings (Controls
    /// notice, resume mode, steal computations).
    pub fn resolve_with_warnings(&self, data_root: &Path) -> (ResolvedConfig, Vec<String>) {
        resolve_game_config_with_warnings(
            &self.config_layers(data_root),
            self.rules(data_root).as_ref(),
        )
    }

    /// The game's pad actions (input conflict rules: PS1 L2/R2 take the triggers from the
    /// hold hotkeys) and the defaults of the core that plays it; `None` for an unknown
    /// system id.
    pub fn rules(&self, data_root: &Path) -> Option<GameRules> {
        let spec = system_catalog::system(&self.system)?;
        let system = pad_actions_of_edition(spec);
        // Phones have rules of their own (`mobile_rewinds`).
        let core = self.core(data_root).filter(|_| !cfg!(mobile));
        Some(GameRules {
            core: core.map_or_else(
                || system.clone(),
                |core| system_catalog::pad_actions_for(spec, core),
            ),
            system,
            rewind_buffer_mb: core.and_then(|core| core.rewind_buffer_mb),
        })
    }

    /// The game's save folder, or `None` when there is no ROM to key it on (no
    /// stored path, or the ROM is missing): the game then has no save states.
    pub fn saves_dir(&self, data_root: &Path) -> Option<PathBuf> {
        (!self.missing && !self.rom_path.as_os_str().is_empty()).then(|| {
            ipc_protocol::saves_dir_for_game(
                data_root,
                &self.system,
                &self.rom_path,
                &self.content_sha1,
            )
        })
    }
}

/// `busy` when `running_game` (the active session's game) is `game_id`: the
/// runner may be writing the same files. Callers hold the session lock across
/// their file work, so a Play cannot start in between.
pub fn ensure_idle(running_game: Option<i64>, game_id: i64) -> CommandResult<()> {
    if running_game == Some(game_id) {
        return Err(CommandError::new(
            "busy",
            "Close the game first: it is running right now.",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "runner_config_parity_tests.rs"]
mod runner_config_parity_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn target(rom: &str, missing: bool) -> GameDataTarget {
        GameDataTarget {
            system: "snes".into(),
            rom_path: rom.into(),
            content_sha1: "6b47bb75d16514b6a476aa0c73a683a2a4c18765".into(),
            missing,
        }
    }

    #[test]
    fn paths_match_the_shared_layout() {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let game = target("E:/ROMs/Chrono Trigger.sfc", false);
        // The default depends on whether our core lies beside the test exe.
        config_layers::write_core_choice(root, &game.system, "snes9x").unwrap();
        let layers = game.config_layers(root);
        let config = root.join("config");
        assert_eq!(layers.core, config.join("core").join("snes9x.toml"));
        assert_eq!(
            layers.game,
            config
                .join("game")
                .join("snes")
                .join("Chrono Trigger [6B47BB75].toml")
        );
        assert_eq!(
            game.saves_dir(root),
            Some(
                root.join("saves")
                    .join("snes")
                    .join("Chrono Trigger [6B47BB75]")
            )
        );
    }

    /// Needs the built core beside the test exe (`cargo test --workspace` or
    /// `cargo build -p nostyra-snes` puts it there); skips with a note without it.
    #[test]
    fn the_core_layer_follows_the_chosen_core() {
        let own = &system_catalog::NOSTYRA_SNES;
        if crate::bundled_core_path::bundled_core_path(own).is_none() {
            eprintln!("skipped: {} is not built", own.library_stem);
            return;
        }
        let data = tempfile::tempdir().unwrap();
        let game = target("Chrono Trigger.sfc", false);
        let core_layer = |chosen| {
            config_layers::write_core_choice(data.path(), &game.system, chosen).unwrap();
            game.config_layers(data.path()).core
        };
        let folder = data.path().join("config").join("core");
        assert_eq!(core_layer(own.id), folder.join("nostyra_snes.toml"));
        assert_eq!(core_layer("snes9x"), folder.join("snes9x.toml"));
    }

    /// PCSX ReARMed plays, which has no L3: a hold hotkey on the stick click goes on
    /// working, so nothing is said about it. The row of L3 is there for our core.
    #[test]
    fn only_the_core_that_plays_has_conflicts() {
        let data = tempfile::tempdir().unwrap();
        let mut game = target("Game.cue", false);
        game.system = "psx".into();
        config_layers::write_core_choice(data.path(), &game.system, "pcsx-rearmed").unwrap();
        let global = config_layers::global_config_path(data.path());
        let hold = "hotkeys_gamepad.rewind_hold";
        let click = config_layers::Value::from(vec!["left_stick"]);
        config_layers::set_layer_value(&global, hold, Some(click)).unwrap();
        let (config, warnings) = game.resolve_with_warnings(data.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.input.hotkeys_gamepad["rewind_hold"], ["left_stick"]);
        assert_eq!(config.input.gamepad["l3"], ["left_stick"]);
        assert_eq!(config.input.keyboard["lstick_right"], ["KeyL"]);
    }

    #[test]
    fn no_saves_dir_without_a_usable_rom() {
        assert_eq!(target("", false).saves_dir(Path::new("data")), None);
        assert_eq!(target("a.sfc", true).saves_dir(Path::new("data")), None);
    }

    #[test]
    fn busy_only_for_the_running_game() {
        assert!(ensure_idle(None, 1).is_ok());
        assert!(ensure_idle(Some(2), 1).is_ok());
        assert_eq!(ensure_idle(Some(1), 1).unwrap_err().kind, "busy");
    }
}
