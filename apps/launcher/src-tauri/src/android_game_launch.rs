//! Android Play entry point. The selected SAF ROM is staged and reidentified.
use crate::{
    android_rom_files,
    android_staged_game::{accepts_extension, StagedGame},
    app_events::{emit, SessionEndedPayload, SessionPayload, SESSION_ENDED, SESSION_STARTED},
    app_state::{lock, ActiveSession, AppState},
    cloud_unit_guard::{clear_units_for_play, session_unit_keys},
    command_error::{CommandError, CommandResult},
    commands::game_data_target::GameDataTarget,
};
use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use tauri::{plugin::PluginHandle, AppHandle, Manager};

static ACTIVE: OnceLock<Mutex<Option<(AppHandle, i64, StagedGame)>>> = OnceLock::new();
fn active() -> &'static Mutex<Option<(AppHandle, i64, StagedGame)>> {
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
    if !system_catalog::plays_on_android(system.id) {
        return Err(CommandError::invalid(
            "This system is unavailable on Android.",
        ));
    }
    let core = system.default_core_id;
    let target = GameDataTarget::from_game(&game);
    let mut slot = lock(&state.session);
    if slot.is_some() {
        return Err(CommandError::new("busy", "A game is already running."));
    }
    let keys = session_unit_keys(&target);
    clear_units_for_play(&state.cloud, &keys);
    let plugin = app.state::<PluginHandle<tauri::Wry>>();
    let siblings = android_rom_files::list_siblings(plugin.inner(), &game.rom_path);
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
    let staged = StagedGame::new(&game.rom_path, extension, &files, |uri, limit| {
        android_rom_files::stage_file_up_to(plugin.inner(), uri, limit)
    })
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
        let owner = crate::android_drive_auth::owner_key(&state.paths.data_root)
            .map_err(|error| CommandError::new("storage", error.to_string()))?;
        let save = if disc || system.id == system_catalog::LYNX.id {
            // Disc memory cards and Handy's direct EEPROM file are local to this account.
            save.join("android-accounts")
                .join(owner.as_deref().unwrap_or("local"))
        } else {
            save
        };
        if let Some(owner) = owner.as_deref().filter(|_| !disc) {
            let units = crate::cloud_unit_guard::game_sync_units(&state.paths.data_root, &target)
                .map_err(CommandError::invalid)?;
            for unit in units {
                crate::android_account_saves::restore(&state.paths.data_root, owner, &unit)
                    .map_err(|_| {
                        CommandError::new("storage", "Cannot restore this account's save.")
                    })?;
            }
        }
        let mut journal = state
            .paths
            .data_root
            .join("android-checkpoints")
            .join(&game.platform_id)
            .join(&game.sha1);
        if disc {
            journal.push(owner.as_deref().unwrap_or("local"));
        }
        let states = state
            .paths
            .data_root
            .join("android-states")
            .join(owner.as_deref().unwrap_or("local"))
            .join(&game.platform_id)
            .join(&game.sha1);
        let (config, _) = crate::commands::input_config_view::resolve_global_only(
            &config_layers::global_config_path(&state.paths.data_root),
        );
        let credentials = if config.achievements.enabled {
            crate::android_ra_credentials::load(app).ok().flatten()
        } else {
            None
        };
        let fallback_console = if config.achievements.patched_rom_fallback && credentials.is_some()
        {
            system.ra_console_id.map(u32::from)
        } else {
            None
        };
        let (patch_notice, original_rom_hash) = if disc {
            (None, None)
        } else {
            android_rom_files::apply_patches(plugin.inner(), siblings, &rom, fallback_console)
        };
        let achievements = credentials.and_then(|credentials| {
            let request = achievements::hash_request(system, &rom, None).ok()?;
            Some(crate::android_achievements::Launch {
                app: app.clone(),
                root: crate::android_ra_credentials::account_root(
                    &state.paths.data_root,
                    &credentials.user,
                ),
                credentials,
                request,
                content_id: game.sha1.clone(),
                original_rom_hash,
            })
        });
        crate::android_achievements::prepare(achievements);
        let system_dir = ipc_protocol::system_dir(&state.paths.data_root);
        *slot = Some(ActiveSession {
            game_id,
            unit_keys: keys,
            control: None,
        });
        *lock(active()) = Some((app.clone(), game_id, staged));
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
    }
    result
}

pub fn finished() {
    let Some((app, game_id, staged)) = lock(active()).take() else {
        return;
    };
    let state = app.state::<AppState>();
    let mut slot = lock(&state.session);
    if slot.as_ref().is_some_and(|s| s.game_id == game_id) {
        *slot = None;
    }
    drop(slot);
    drop(staged);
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
