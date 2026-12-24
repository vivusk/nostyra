//! The part of a run from `CoreSession::load` to the end of the game (window,
//! headless or `--print-config`), split from `main.rs`. Owns the teardown guard: it is
//! declared right after the value owning the session on every path, so the
//! teardown watchdog arms just before the session (and the core) unloads:
//! after the load with `EXIT_RUNTIME` (early `?` returns), re-bound with the run's
//! own code after the window loop (declared after `app`) and inside
//! `headless_runner::run` (declared after its `session` parameter).

use std::cell::Cell;
use std::path::{Path, PathBuf};

use anyhow::Context;
use libretro_host::{CoreSession, SessionConfig};
use system_catalog::Media;
use winit::event_loop::EventLoop;

use crate::achievement_session::{start_for_runner, SessionStart};
use crate::core_switch_save_backup;
use crate::emulation_main_loop::EmulationApp;
use crate::game_save_data::GameSaveData;
use crate::headless_runner;
use crate::hw_render_setup::HwRenderSetup;
use crate::netplay_launch::{self, LoadedFacts, NetplayLaunch};
use crate::process_hard_exit::teardown_watchdog::{TeardownWatchdog, TestTeardownDelay};
use crate::rom_soft_patching::{self, SoftPatchedRom};
use crate::runner_cli_args::RunnerCliArgs;
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_effective_config::{self, EffectiveConfig};
use crate::runner_exit_codes::{exit_code_for, EXIT_RUNTIME};
use crate::runner_session_config;
use crate::sdl_runtime::SdlRuntime;
use crate::session_reporter::SessionReporter;

/// Everything `main` resolved before the core is loaded.
pub struct PreparedLaunch {
    /// Actual ROM for core/achievement I/O (ZIP: owned extraction held by main).
    pub content_rom: PathBuf,
    pub paths: RunnerDataPaths,
    /// Soft patch of a cartridge (discs: none).
    pub patched: SoftPatchedRom,
    pub core_options: Vec<(String, String)>,
    /// RetroAchievements login from the launcher's env (cleared at process start).
    pub ra_login: Option<achievements::Credentials>,
    /// `--netplay`: the checked room seat (M20).
    pub netplay: Option<NetplayLaunch>,
}

/// Loads the core + game and plays it (see the module doc for the guard).
/// `core_kept_loaded` is set before a `keep_library_loaded` core is loaded: `main`
/// then ends the process with `exit_now` (no DLL detach), whatever the outcome.
pub fn run(
    args: &RunnerCliArgs,
    (core, rom): (&Path, &Path),
    (reporter, watchdog, core_kept_loaded): (&SessionReporter, &TeardownWatchdog, &Cell<bool>),
    launch: PreparedLaunch,
) -> anyhow::Result<()> {
    let PreparedLaunch {
        content_rom,
        paths,
        patched,
        core_options,
        ra_login,
        netplay,
    } = launch;
    let (system, core_spec) = (paths.system, paths.core);
    // Disc images are never preloaded (multi-file, hundreds of MB).
    let stage_content = core_spec.stage_content;
    let content = match system.media {
        Media::Cartridge => {
            rom_soft_patching::content_bytes_for_core(&content_rom, &patched, stage_content)
        }
        Media::Disc => None,
    };
    // Outlives `session` (declared first; moved into `EmulationApp` after it).
    let hw_render = HwRenderSetup::new();
    let keep_library_loaded = core_spec.keep_library_loaded;
    core_kept_loaded.set(keep_library_loaded); // even a failed load leaves it mapped

    // `--print-config` plays nothing: the core, which may write save files by itself as
    // soon as it closes, gets an empty folder, and there is nothing to back up.
    let no_saves = args
        .print_config
        .then(|| tempfile::Builder::new().prefix("nostyra-config-").tempdir())
        .transpose()
        .context("cannot create a temporary folder")?;
    // Before the load: some cores read and write their save files by themselves.
    let own_saves = !args.print_config && netplay_launch::plays_own_saves(netplay.as_ref());
    let backup_notice = own_saves
        .then(|| core_switch_save_backup::back_up(&paths))
        .flatten();
    let mut session = CoreSession::load(SessionConfig {
        core_path: core,
        rom_path: &content_rom,
        system_dir: &paths.system_dir,
        save_dir: no_saves.as_ref().map_or(&paths.saves_dir, |dir| dir.path()),
        rom_data: content.as_deref(),
        staging_dir: Some(&paths.staging_dir),
        core_options: &core_options,
        hw_render: Some(hw_render.as_provider()),
        keep_library_loaded,
        stage_content,
    })
    .with_context(|| format!("cannot start {} with {}", rom.display(), core.display()))?;
    let _slow_teardown = TestTeardownDelay; // debug test hook: drops after the guard armed
    let guard = watchdog.guard(EXIT_RUNTIME);
    let players = netplay_launch::players(netplay.as_ref());
    runner_session_config::configure_session(&mut session, (system, core_spec), players)?;
    let config = EffectiveConfig::resolve(&paths, rom, &session.core_info().name, args);
    if args.print_config {
        let printed = runner_effective_config::print(config.resolved(), system.id);
        let _guard = guard.with_code(code_of(&printed));
        return printed;
    }

    // After the load, before the first frame; dropped before `session` on every path.
    let start = SessionStart {
        config: &config.resolved().achievements,
        env_credentials: ra_login,
        data_root: &paths.data_root,
        content_id: &paths.content_sha1,
        system,
        core: core_spec,
        rom: &content_rom,
        patched: patched.data.clone(),
        core_stem: &core
            .file_stem()
            .map_or(String::new(), |s| s.to_string_lossy().into_owned()),
        core_version: &session.core_info().version,
        library_name: &session.core_info().name,
        core_options: &core_options,
        hardcore_ui: achievements::hardcore_ui_enabled(),
    };
    // Spectators never play: no achievement session.
    let spectator = netplay_launch::is_spectator(netplay.as_ref());
    let achievements = (!spectator)
        .then(|| start_for_runner(start, reporter))
        .flatten();

    if let Some(frames) = args.headless_frames {
        reporter.started(&session.core_info().name, &paths.pending_sessions_dir);
        let run = (frames, achievements);
        return headless_runner::run(session, guard, run, args, &paths, &patched);
    }

    let saves =
        GameSaveData::load(&paths, &mut session, args.start_slot()).with_soft_patch(&patched);
    let facts = LoadedFacts {
        core_path: core,
        content_rom: &content_rom,
        patched: &patched,
        paths: &paths,
        core_options: &core_options,
    };
    let netplay = netplay
        .map(|launch| netplay_launch::start(launch, &mut session, &facts, reporter))
        .transpose()?;
    let (sdl, gamepads) = SdlRuntime::init().context("cannot initialise SDL")?;
    let event_loop = EventLoop::new().context("cannot create event loop")?;
    let mut app = EmulationApp::new(
        session, hw_render, saves, sdl, gamepads, args, reporter, &paths, config,
    );
    app.attach_achievements(achievements);
    app.set_start_notice(backup_notice);
    if let Some(netplay) = netplay {
        app.attach_netplay(netplay);
    }
    let ran = event_loop.run_app(&mut app).context("event loop failed");
    let finished = app.finish(); // resume point + final SRAM flush (flush even if the loop errored)
    let result = ran.and(finished);
    // Declared after `app`: arms with the run's code before the session in it drops.
    let _guard = guard.with_code(code_of(&result));
    result
}

/// Exit code of a finished run: 0, or the error's (`exit_code_for`).
pub fn code_of(result: &anyhow::Result<()>) -> u8 {
    result.as_ref().map_or_else(exit_code_for, |()| 0)
}
