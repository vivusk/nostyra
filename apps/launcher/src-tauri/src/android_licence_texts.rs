#[cfg(target_os = "android")]
use tauri::{plugin::PluginHandle, Manager};

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn list_android_licences(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Listing {
        names: Vec<String>,
    }
    app.state::<PluginHandle<tauri::Wry>>()
        .run_mobile_plugin_async::<Listing>("listLicences", ())
        .await
        .map(|listing| listing.names)
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn read_android_licence(app: tauri::AppHandle, name: String) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Licence {
        text: String,
    }
    app.state::<PluginHandle<tauri::Wry>>()
        .run_mobile_plugin_async::<Licence>("readLicence", serde_json::json!({ "name": name }))
        .await
        .map(|licence| licence.text)
        .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn list_android_licences() -> Result<Vec<String>, String> {
    Err("Android licences are unavailable on this platform".into())
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn read_android_licence(name: String) -> Result<String, String> {
    let _ = name;
    Err("Android licences are unavailable on this platform".into())
}
