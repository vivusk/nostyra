//! Android Play entry point. The selected SAF ROM is staged and reidentified.
use crate::{
    android_rom_files,
    app_events::{emit, SessionEndedPayload, SessionPayload, SESSION_ENDED, SESSION_STARTED},
    app_state::{lock, ActiveSession, AppState},
    cloud_unit_guard::{clear_units_for_play, session_unit_keys},
    command_error::{CommandError, CommandResult},
    commands::game_data_target::GameDataTarget,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock},
};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

static ACTIVE: OnceLock<Mutex<Option<(AppHandle, i64, PathBuf)>>> = OnceLock::new();
fn active() -> &'static Mutex<Option<(AppHandle, i64, PathBuf)>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Launch<'a> {
    core: &'a str,
    rom: String,
    system: String,
    save: String,
    journal: String,
    states: String,
    patch_notice: Option<String>,
}

pub fn start(app: &AppHandle, game_id: i64) -> CommandResult<()> {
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
    if ![
        system_catalog::NES.id,
        system_catalog::SNES.id,
        system_catalog::GBA.id,
    ]
    .contains(&system.id)
    {
        return Err(CommandError::invalid(
            "This system is unavailable on Android.",
        ));
    }
    let core = system.default_core_id;
    let extension = system.extensions[0];
    let target = GameDataTarget::from_game(&game);
    let mut slot = lock(&state.session);
    if slot.is_some() {
        return Err(CommandError::new("busy", "A game is already running."));
    }
    let keys = session_unit_keys(&target);
    clear_units_for_play(&state.cloud, &keys);
    let plugin = app.state::<PluginHandle<tauri::Wry>>();
    let old = android_rom_files::stage_file(plugin.inner(), &game.rom_path)
        .map_err(|error| CommandError::new("storage", error))?;
    let rom = old.with_extension(extension);
    if let Err(error) = std::fs::rename(&old, &rom) {
        let _ = std::fs::remove_file(&old);
        return Err(CommandError::new("storage", error.to_string()));
    }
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
        let owner = crate::android_drive_auth::owner_key(&state.paths.data_root)
            .map_err(|error| CommandError::new("storage", error.to_string()))?;
        if let Some(owner) = owner.as_deref() {
            let units = crate::cloud_unit_guard::game_sync_units(&state.paths.data_root, &target)
                .map_err(CommandError::invalid)?;
            for unit in units {
                crate::android_account_saves::restore(&state.paths.data_root, owner, &unit)
                    .map_err(|_| {
                        CommandError::new("storage", "Cannot restore this account's save.")
                    })?;
            }
        }
        let journal = state
            .paths
            .data_root
            .join("android-checkpoints")
            .join(&game.platform_id)
            .join(&game.sha1);
        let states = state
            .paths
            .data_root
            .join("android-states")
            .join(owner.as_deref().unwrap_or("local"))
            .join(&game.platform_id)
            .join(&game.sha1);
        let patch_notice = android_rom_files::apply_patches(plugin.inner(), &game.rom_path, &rom);
        let (config, _) = crate::commands::input_config_view::resolve_global_only(
            &config_layers::global_config_path(&state.paths.data_root),
        );
        let achievements = if config.achievements.enabled {
            match (
                crate::android_ra_credentials::load(app),
                achievements::hash_request(system, &rom, None),
            ) {
                (Ok(Some(credentials)), Ok(request)) => Some(crate::android_achievements::Launch {
                    app: app.clone(),
                    root: crate::android_ra_credentials::account_root(
                        &state.paths.data_root,
                        &credentials.user,
                    ),
                    credentials,
                    request,
                    content_id: game.sha1.clone(),
                }),
                _ => None,
            }
        } else {
            None
        };
        crate::android_achievements::prepare(achievements);
        let system_dir = ipc_protocol::system_dir(&state.paths.data_root);
        *slot = Some(ActiveSession {
            game_id,
            unit_keys: keys,
            control: None,
        });
        *lock(active()) = Some((app.clone(), game_id, rom.clone()));
        let launch = Launch {
            core,
            rom: rom.to_string_lossy().into_owned(),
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
        crate::android_achievements::prepare(None);
        *slot = None;
        lock(active()).take();
        let _ = std::fs::remove_file(rom);
    }
    result
}

pub fn finished() {
    let Some((app, game_id, rom)) = lock(active()).take() else {
        return;
    };
    let state = app.state::<AppState>();
    let mut slot = lock(&state.session);
    if slot.as_ref().is_some_and(|s| s.game_id == game_id) {
        *slot = None;
    }
    drop(slot);
    let _ = std::fs::remove_file(rom);
    crate::cloud_app_host::spawn_push_after_session(&app, game_id);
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
