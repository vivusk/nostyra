//! Opens the editor of a system's touch controls on phones, without a game.

#[cfg(mobile)]
#[tauri::command]
pub async fn edit_mobile_controls(app: tauri::AppHandle, system_id: String) -> Result<(), String> {
    use tauri::{plugin::PluginHandle, Manager};

    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Pad {
        core: &'static str,
        system_label: &'static str,
        rewind: bool,
    }

    tauri::async_runtime::spawn_blocking(move || {
        let system = system_catalog::system(&system_id).ok_or("Unknown system.")?;
        let root = &app.state::<crate::app_state::AppState>().paths.data_root;
        let core = crate::mobile_platform_catalog::chosen_mobile_core(root, system.id)
            .ok_or("This app does not play that system.")?
            .core;
        let pad = Pad {
            core: core.id,
            system_label: system.short_label,
            rewind: system_catalog::mobile_rewinds(system.id),
        };
        app.state::<PluginHandle<tauri::Wry>>()
            .run_mobile_plugin::<serde_json::Value>("editControls", pad)
            .map(drop)
            .map_err(|error| {
                tracing::warn!(%error, "touch control editor failed");
                error.to_string()
            })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(mobile))]
#[tauri::command]
pub async fn edit_mobile_controls() -> Result<(), String> {
    Err("Only phones and tablets have touch controls.".into())
}
