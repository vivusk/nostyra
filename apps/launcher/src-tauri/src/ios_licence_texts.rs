//! Keep the Android command names so both mobile editions use the same UI.
use std::path::PathBuf;
use tauri::Manager;

fn directory(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .resource_dir()
        .map(|path| path.join("core-notices"))
        .map_err(|e| e.to_string())
}

fn is_notice(name: &str) -> bool {
    name == "NOTICE.txt"
        || ((name.starts_with("LICENSE-") || name.starts_with("THIRD-PARTY-"))
            && name.ends_with(".txt")
            && !name.contains('/'))
}

#[tauri::command]
pub async fn list_android_licences(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(directory(&app)?).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        if let Some(name) = name.to_str().filter(|name| is_notice(name)) {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

#[tauri::command]
pub async fn read_android_licence(app: tauri::AppHandle, name: String) -> Result<String, String> {
    if !is_notice(&name) {
        return Err("Invalid licence name".into());
    }
    std::fs::read_to_string(directory(&app)?.join(name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::is_notice;

    #[test]
    fn accepts_bundled_licence_filenames() {
        for name in [
            "NOTICE.txt",
            "LICENSE-rcheevos.txt",
            "THIRD-PARTY-RUST.txt",
            "THIRD-PARTY-NPM.txt",
        ] {
            assert!(is_notice(name));
        }
        for name in [
            "THIRD-PARTY-NPM.json",
            "THIRD-PARTY-../secret.txt",
            "../NOTICE.txt",
        ] {
            assert!(!is_notice(name));
        }
    }
}
