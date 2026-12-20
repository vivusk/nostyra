//! Register the native game screen on iOS only.
#![cfg(target_os = "ios")]
#![deny(unsafe_code)]

use tauri::{plugin::TauriPlugin, Manager, Runtime};

tauri::ios_plugin_binding!(init_plugin_nostyra);

/// Keep Swift registration private to the launcher.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("nostyra")
        .setup(|app, api| {
            app.manage(api.register_ios_plugin(init_plugin_nostyra)?);
            Ok(())
        })
        .build()
}
