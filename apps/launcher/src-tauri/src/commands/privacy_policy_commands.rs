//! Settings → About → Privacy policy.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use super::blocking::run_blocking;
use crate::command_error::{CommandError, CommandResult};

/// The published policy; app stores require a link to it inside the app.
const PRIVACY_POLICY_URL: &str = "https://nostyra.com/privacy/";

/// Opens the policy in the system browser (fixed url, never from the UI).
#[tauri::command]
pub async fn open_privacy_policy(app: AppHandle) -> CommandResult<()> {
    run_blocking(move || {
        app.opener()
            .open_url(PRIVACY_POLICY_URL, None::<&str>)
            .map_err(|err| CommandError::new("storage", format!("Cannot open the browser: {err}")))
    })
    .await
}
