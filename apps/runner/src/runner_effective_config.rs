//! The runner's effective config: config layers (global → system → core → game)
//! resolved after the core loads (the core layer needs its `library_name`), then
//! the hidden CLI overrides on top. The loop keeps its own live copy (pause-menu
//! changes apply to this session only); [`EffectiveConfig`] remembers the layer
//! paths so the menu can write changed keys to a layer and re-resolve
//! (`layer_saves`).

use std::path::Path;

use config_layers::{
    core_layer_id, resolve_config_with_warnings, resolve_game_config_with_warnings,
    ConfigLayerPaths, GameRules, ResolvedConfig, VideoScaling,
};
use input_mapping::InputBindings;
use system_catalog::{CoreSpec, PlayerOption, SystemSpec};
use video_renderer::ScalingMode;

use crate::ipc_event_writer::write_stdout;
use crate::runner_cli_args::RunnerCliArgs;
use crate::runner_core_options::{apply_graphics_setting, chosen_by_player};
use crate::runner_data_paths::RunnerDataPaths;

mod layer_saves;
#[cfg(test)]
mod system_trigger_tests;

pub use layer_saves::SaveTarget;

/// CLI flags that win over every layer (kept so a re-resolve applies them again).
#[derive(Debug, Clone, Default)]
struct CliOverrides {
    fullscreen: bool,
    shader: Option<String>,
    run_ahead: Option<u8>,
    rewind: Option<bool>,
}

impl CliOverrides {
    fn from_args(args: &RunnerCliArgs) -> Self {
        Self {
            fullscreen: args.fullscreen,
            shader: args.shader.clone(),
            run_ahead: args.run_ahead,
            rewind: args.rewind,
        }
    }
}

/// Layer files of this game + CLI overrides, and the config they resolve to.
pub struct EffectiveConfig {
    layers: ConfigLayerPaths,
    cli: CliOverrides,
    /// The game's pad actions (input conflict rules, e.g. PS1 L2/R2 on triggers) and the
    /// core's defaults; the launcher resolves with the same ones.
    rules: GameRules,
    core: &'static CoreSpec,
    /// The core options that the menu shows and saves.
    player_options: Vec<&'static PlayerOption>,
    /// What the files + CLI give right now (what the next launch would use).
    resolved: ResolvedConfig,
}

impl EffectiveConfig {
    /// Layers for this game and core, then CLI flags.
    pub fn resolve(
        paths: &RunnerDataPaths,
        rom: &Path,
        core_library_name: &str,
        args: &RunnerCliArgs,
    ) -> Self {
        let layers = layers_of(paths, rom, &core_layer_id(core_library_name));
        let config = Self::from_layers(
            layers,
            CliOverrides::from_args(args),
            (paths.system, paths.core),
        );
        tracing::info!(config = ?config.resolved, "config resolved");
        config
    }

    fn from_layers(
        layers: ConfigLayerPaths,
        cli: CliOverrides,
        (system, core): (&SystemSpec, &'static CoreSpec),
    ) -> Self {
        let mut config = Self {
            layers,
            cli,
            rules: GameRules {
                core: system_catalog::pad_actions_for(system, core),
                system: system_catalog::pad_actions_of_every_core(system),
                rewind_buffer_mb: core.rewind_buffer_mb,
            },
            core,
            player_options: core.player_options_on(system.id),
            resolved: ResolvedConfig::default(),
        };
        config.reload();
        config
    }

    pub fn resolved(&self) -> &ResolvedConfig {
        &self.resolved
    }

    /// The options of the core that this game's menu has.
    pub fn player_options(&self) -> Vec<&'static PlayerOption> {
        self.player_options.clone()
    }

    /// The bindings of this session, with their warnings. An action that only another core
    /// of the system knows does nothing and takes no input from a hotkey.
    pub fn bindings(&self) -> (InputBindings, Vec<String>) {
        InputBindings::from_config(&self.resolved.input, Some(&self.rules.core))
    }

    /// Re-reads every layer (after a menu write) and re-applies the CLI flags.
    fn reload(&mut self) {
        let (resolved, warnings) =
            resolve_game_config_with_warnings(&self.layers, Some(&self.rules));
        for warning in warnings {
            tracing::warn!("input binding conflict: {warning}");
        }
        self.resolved = resolved;
        apply_graphics_setting(self.core, &mut self.resolved);
        apply_cli_overrides(&mut self.resolved, &self.cli);
    }
}

fn layers_of(paths: &RunnerDataPaths, rom: &Path, core_id: &str) -> ConfigLayerPaths {
    let system = paths.system.id;
    ConfigLayerPaths::new(&paths.data_root, system, core_id, rom, &paths.content_sha1)
}

/// The core options the player saved for this game. They are needed before the core is
/// loaded, when only the registry knows its layer; [`EffectiveConfig::resolve`] warns of
/// what is wrong in the files.
pub fn player_core_options(paths: &RunnerDataPaths, rom: &Path) -> Vec<(String, String)> {
    if paths.core.player_options.is_empty() {
        return Vec::new();
    }
    let layers = layers_of(paths, rom, paths.core.id);
    let (mut config, _) = resolve_config_with_warnings(&layers, None);
    apply_graphics_setting(paths.core, &mut config);
    chosen_by_player(paths.core, &config.core_options)
}

fn apply_cli_overrides(config: &mut ResolvedConfig, cli: &CliOverrides) {
    config.video.start_fullscreen |= cli.fullscreen;
    if let Some(shader) = &cli.shader {
        config.video.shader.clone_from(shader);
    }
    if let Some(frames) = cli.run_ahead {
        config.latency.run_ahead_frames = frames;
    }
    if let Some(enabled) = cli.rewind {
        config.rewind.enabled = enabled;
    }
}

/// `--print-config`: the effective config as pretty JSON on stdout.
pub fn print(config: &ResolvedConfig, system_id: &str) -> anyhow::Result<()> {
    let mut json = serde_json::to_value(config)?;
    if let Some(object) = json.as_object_mut() {
        object.insert("system".into(), system_id.into());
    }
    write_stdout(&format!("{}\n", serde_json::to_string_pretty(&json)?));
    Ok(())
}

/// Presenter scaling for the `video.scaling` setting.
pub fn scaling_mode(scaling: VideoScaling) -> ScalingMode {
    match scaling {
        VideoScaling::Aspect => ScalingMode::AspectFit,
        VideoScaling::Integer => ScalingMode::Integer,
        VideoScaling::Stretch => ScalingMode::Stretch,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code: panics are the failure signal

    use clap::Parser;

    use super::*;

    #[test]
    fn cli_flags_override_layers() {
        let mut config = ResolvedConfig::default();
        config.video.shader = "crt-geom".into();
        config.rewind.enabled = true;
        let args = RunnerCliArgs::try_parse_from([
            "nostyra-runner",
            "--core",
            "c",
            "--rom",
            "r",
            "--fullscreen",
            "--run-ahead",
            "2",
            "--rewind",
            "off",
        ])
        .unwrap();
        apply_cli_overrides(&mut config, &CliOverrides::from_args(&args));
        assert!(config.video.start_fullscreen);
        assert_eq!(config.video.shader, "crt-geom"); // no flag: layer value kept
        assert_eq!(config.latency.run_ahead_frames, 2);
        assert!(!config.rewind.enabled);
    }

    #[test]
    fn the_core_gets_what_was_saved_for_the_game_before_it_starts() {
        let root = tempfile::tempdir().unwrap();
        let game = |core| {
            let game = (&system_catalog::NINTENDO_64, core);
            let rom = Path::new("Game.z64");
            let paths = RunnerDataPaths::resolve(Some(root.path()), rom, game, Some("ab12"));
            player_core_options(&paths.unwrap(), rom)
        };
        let own = &system_catalog::NOSTYRA_N64;
        assert!(game(own).is_empty());
        let layer = root.path().join("config/core/nostyra_n64.toml");
        let pak = "nostyra_n64_pak1";
        let value = config_layers::Value::from("rumble pak");
        let key = config_layers::core_option_layer_key(pak);
        config_layers::set_layer_value(&layer, &key, Some(value)).unwrap();
        assert_eq!(game(own), [(pak.to_owned(), "rumble pak".to_owned())]);
        assert!(game(&system_catalog::MUPEN64PLUS_NEXT).is_empty());
    }

    #[test]
    fn the_graphics_setting_reaches_the_core_and_the_menu_keeps_it_there() {
        let root = tempfile::tempdir().unwrap();
        let rom = Path::new("Game.iso");
        let paths = |system, core| {
            let game = (system, core);
            RunnerDataPaths::resolve(Some(root.path()), rom, game, Some("ab12")).unwrap()
        };
        let ps2 = paths(&system_catalog::PS2, &system_catalog::NOSTYRA_PS2);
        let cube = paths(&system_catalog::GC, &system_catalog::NOSTYRA_GAMECUBE);
        let set = |value: &str| {
            let global = config_layers::global_config_path(root.path());
            let value = Some(config_layers::Value::from(value));
            config_layers::set_layer_value(&global, "video.graphics", value).unwrap();
        };
        let low = [("nostyra_ps2_graphics".to_owned(), "low".to_owned())];
        assert!(player_core_options(&ps2, rom).is_empty());
        set("low");
        assert_eq!(player_core_options(&ps2, rom), low);
        assert!(player_core_options(&cube, rom).is_empty());
        set("high");
        assert!(player_core_options(&ps2, rom).is_empty());
        let sharper = [("nostyra_gamecube_resolution".to_owned(), "2x".to_owned())];
        assert_eq!(player_core_options(&cube, rom), sharper);

        // The row of the menu is the setting itself.
        set("low");
        let layers = layers_of(&ps2, rom, "nostyra_ps2");
        let game = (ps2.system, ps2.core);
        let mut config = EffectiveConfig::from_layers(layers, CliOverrides::default(), game);
        let mut live = config.resolved().clone();
        assert_eq!(live.core_options["nostyra_ps2_graphics"], "low");
        live.core_options
            .insert("nostyra_ps2_graphics".into(), "normal".into());
        assert_eq!(config.save_changes(&live, SaveTarget::Game).unwrap(), 1);
        assert!(player_core_options(&ps2, rom).is_empty());
        let text = std::fs::read_to_string(&config.layers.game).unwrap();
        assert!(text.contains("graphics = \"normal\"") && !text.contains("core_options"));
        config.reset_game_layer().unwrap();
        assert_eq!(player_core_options(&ps2, rom), low);
    }

    #[test]
    fn scaling_maps_to_presenter_modes() {
        assert_eq!(scaling_mode(VideoScaling::Aspect), ScalingMode::AspectFit);
        assert_eq!(scaling_mode(VideoScaling::Integer), ScalingMode::Integer);
        assert_eq!(scaling_mode(VideoScaling::Stretch), ScalingMode::Stretch);
    }
}
