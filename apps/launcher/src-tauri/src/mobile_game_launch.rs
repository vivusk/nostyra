//! Mobile Play entry point. The selected ROM is staged and reidentified.
use crate::{
    app_events::{emit, SessionEndedPayload, SessionPayload, SESSION_ENDED, SESSION_STARTED},
    app_state::{lock, ActiveSession, AppState},
    cloud_unit_guard::{clear_units_for_play, mobile_save_dir, session_unit_keys},
    command_error::{CommandError, CommandResult},
    commands::game_data_target::GameDataTarget,
    mobile_rom_files,
    mobile_staged_game::{accepts_extension, StagedGame},
};
use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

static ACTIVE: OnceLock<Mutex<Option<(AppHandle, i64, StagedGame)>>> = OnceLock::new();
fn active() -> &'static Mutex<Option<(AppHandle, i64, StagedGame)>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}
pub fn has_active_launch() -> bool {
    lock(active()).is_some()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Launch<'a> {
    core: &'a str,
    system_label: &'a str,
    rewind: bool,
    resume: bool,
    auto_save: bool,
    rom: String,
    #[cfg(all(target_os = "ios", feature = "ios-bench"))]
    benchmark_id: String,
    system: String,
    save: String,
    journal: String,
    states: String,
    patch_notice: Option<String>,
}

pub fn start(app: &AppHandle, game_id: i64, resume: bool) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let game = storage_db::get_game(&state.db(), game_id)?
        .ok_or_else(|| CommandError::invalid("This game is no longer in the library."))?;
    if game.missing {
        return Err(CommandError::invalid(
            "The ROM file was not found. Rescan your library.",
        ));
    }
    let system = system_catalog::system(&game.platform_id)
        .ok_or_else(|| CommandError::invalid("Unknown system"))?;
    let Some(core) = crate::mobile_platform_catalog::mobile_core_id(system.id) else {
        return Err(CommandError::invalid(
            "This system is unavailable on this device.",
        ));
    };
    let target = GameDataTarget::from_game(&game);
    let mut slot = lock(&state.session);
    if slot.is_some() {
        return Err(CommandError::new("busy", "A game is already running."));
    }
    let keys = session_unit_keys(&target);
    clear_units_for_play(&state.cloud, &keys);
    let plugin = app
        .try_state::<PluginHandle<tauri::Wry>>()
        .ok_or_else(|| CommandError::invalid("Folder provider unavailable"))?;
    let siblings = mobile_rom_files::list_siblings(plugin.inner(), &game.rom_path);
    let disc = system.media == system_catalog::Media::Disc;
    if disc && siblings.is_err() {
        return Err(CommandError::invalid(
            "Cannot find the disc in its ROM folder.",
        ));
    }
    let extension = siblings
        .as_ref()
        .ok()
        .and_then(|siblings| siblings.extension(system))
        .filter(|ext| accepts_extension(system, ext))
        .unwrap_or(system.extensions[0]);
    let files = siblings
        .as_ref()
        .map_or_else(|_| Default::default(), |files| files.files());
    let stage = |uri: &str, limit| mobile_rom_files::stage_file_up_to(plugin.inner(), uri, limit);
    let staged = StagedGame::new(&game.rom_path, extension, &files, stage)
        .map_err(|error| CommandError::new("storage", error))?;
    let rom = staged.rom.clone();
    let result = (|| {
        let sha = game_library::game_content_sha1(&rom, system).map_err(CommandError::invalid)?;
        if !sha.eq_ignore_ascii_case(&game.sha1) {
            return Err(CommandError::invalid(
                "The ROM changed since the last scan. Rescan your library.",
            ));
        }
        let save = target
            .saves_dir(&state.paths.data_root)
            .ok_or_else(|| CommandError::invalid("No game save folder"))?;
        let owner = crate::mobile_save_owner::owner_key(&state.paths.data_root)
            .map_err(|error| CommandError::new("storage", error.to_string()))?;
        let account = owner.as_deref().unwrap_or("local");
        let save = mobile_save_dir(save, system.id, account);
        if let Some(owner) = owner.as_deref() {
            let units = crate::cloud_unit_guard::game_sync_units(&state.paths.data_root, &target)
                .map_err(CommandError::invalid)?;
            for unit in units {
                crate::mobile_account_saves::restore(&state.paths.data_root, owner, &unit)
                    .map_err(|_| {
                        CommandError::new("storage", "Cannot restore this account's save.")
                    })?;
            }
        }
        let journal = crate::mobile_account_saves::checkpoint_dir(
            &state.paths.data_root,
            system.id,
            &game.sha1,
            account,
        );
        let states = private_state_dir(&state.paths.data_root, &target, account);
        let (config, _) = crate::commands::input_config_view::resolve_global_only(
            &config_layers::global_config_path(&state.paths.data_root),
        );
        let credentials = if config.achievements.enabled {
            crate::mobile_ra_credentials::load(app).ok().flatten()
        } else {
            None
        };
        let fallback_console = if config.achievements.patched_rom_fallback && credentials.is_some()
        {
            system.ra_console_id.map(u32::from)
        } else {
            None
        };
        let (mut patch_notice, original_rom_hash) = if disc {
            (None, None)
        } else {
            mobile_rom_files::apply_patches(plugin.inner(), siblings, &rom, fallback_console)
        };
        if system.id == system_catalog::GENESIS.id
            && crate::mobile_core_change_backup::preserve(&save, &journal, account)
                .map_err(|e| CommandError::new("storage", e.to_string()))?
        {
            let notice = crate::mobile_core_change_backup::NOTICE;
            patch_notice = Some(match patch_notice {
                Some(patch) => format!("{patch}\n{notice}"),
                None => notice.to_owned(),
            });
        }
        let achievements = credentials.and_then(|credentials| {
            let request = achievements::hash_request(system, &rom, None).ok()?;
            Some(crate::mobile_achievements::Launch {
                app: app.clone(),
                root: crate::mobile_ra_credentials::account_root(
                    &state.paths.data_root,
                    &credentials.user,
                ),
                credentials,
                request,
                content_id: game.sha1.clone(),
                original_rom_hash,
            })
        });
        crate::mobile_achievements::prepare(achievements);
        let system_dir = ipc_protocol::system_dir(&state.paths.data_root);
        *slot = Some(ActiveSession {
            game_id,
            unit_keys: keys,
            control: None,
        });
        drop(slot);
        *lock(active()) = Some((app.clone(), game_id, staged));
        let resume_config = target
            .resolve_with_warnings(&state.paths.data_root)
            .0
            .resume;
        let launch = Launch {
            resume,
            auto_save: resume_config.auto_save,
            core,
            system_label: system.short_label,
            rewind: system_catalog::mobile_rewinds(system.id),
            rom: rom.to_string_lossy().into_owned(),
            #[cfg(all(target_os = "ios", feature = "ios-bench"))]
            benchmark_id: game
                .serial
                .as_deref()
                .filter(|serial| !serial.trim().is_empty())
                .map_or_else(|| format!("game-{game_id}"), str::to_owned),
            system: system_dir.to_string_lossy().into_owned(),
            save: save.to_string_lossy().into_owned(),
            journal: journal.to_string_lossy().into_owned(),
            states: states.to_string_lossy().into_owned(),
            patch_notice,
        };
        let _: serde_json::Value = plugin
            .run_mobile_plugin("startGame", launch)
            .map_err(|e| CommandError::new("session", e.to_string()))?;
        emit(app, SESSION_STARTED, SessionPayload { game_id });
        Ok(())
    })();
    if result.is_err() {
        crate::mobile_achievements::prepare(None);
        let mut slot = lock(&state.session);
        if slot.as_ref().is_some_and(|s| s.game_id == game_id) {
            *slot = None;
        }
        lock(active()).take();
    }
    result
}

pub fn finished(started_at: i64, duration_s: i64) {
    let Some((app, game_id, staged)) = lock(active()).take() else {
        return;
    };
    let state = app.state::<AppState>();
    // A launch that never ran a frame must not appear in play history.
    if started_at > 0 {
        let session = storage_db::NewPlaySession {
            game_id,
            started_at,
            duration_s,
            exit_code: None,
            source_key: None,
        };
        if let Err(err) = storage_db::record_play_session(&state.db(), &session) {
            tracing::warn!(game_id, %err, "cannot record mobile play session");
        }
    }
    let mut slot = lock(&state.session);
    // Capture the destination before releasing the session to account changes.
    let destination = crate::mobile_save_owner::selected(&state.paths.data_root)
        .ok()
        .flatten();
    if slot.as_ref().is_some_and(|s| s.game_id == game_id) {
        *slot = None;
    }
    drop(slot);
    drop(staged);
    if let Some(destination) = destination {
        crate::cloud_app_host::spawn_mobile_push(&app, game_id, destination);
    }
    emit(
        &app,
        crate::app_events::ACHIEVEMENTS_CHANGED,
        SessionPayload { game_id },
    );
    emit(
        &app,
        SESSION_ENDED,
        SessionEndedPayload {
            game_id,
            error: None,
        },
    );
}

pub(crate) fn private_state_dir(
    root: &std::path::Path,
    target: &GameDataTarget,
    account: &str,
) -> std::path::PathBuf {
    root.join("android-states")
        .join(account)
        .join(&target.system)
        .join(&target.content_sha1)
}
