//! Settings → core per system: which cores each system can use, the user's choice, and
//! storing a new one. The choice counts from the next Play (`core_resolution`) and goes to
//! the user's other devices with the cloud saves (`cloud_core_choice_sync`).

use std::path::{Path, PathBuf};

use serde::Serialize;
use system_catalog::{cores_for_system, CoreSpec, SystemSpec, DISPLAY_ORDER};
use tauri::{AppHandle, Manager};

use crate::app_state::AppState;
use crate::bundled_core_path::bundled_core_dirs;
use crate::cloud_core_choice_sync::{spawn_sync_after_choice, while_choices_are_idle};
use crate::cloud_game_sync::CloudHost;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::blocking::run_blocking;
use crate::commands::core_resolution::{core_by_id, default_core_of, is_usable_in, resolve_choice};
use crate::mobile_platform_catalog::mobile_cores_for_system;

/// The core choice of one system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemCoreChoice {
    pub system_id: &'static str,
    pub system_name: &'static str,
    /// The stored id as it is; `None` = never chosen.
    pub stored_core_id: Option<String>,
    /// The core that plays the system now.
    pub effective_core_id: &'static str,
    /// The stored core when it cannot be used here (the default core plays).
    pub unavailable: Option<UnavailableCore>,
    /// Our core first.
    pub options: Vec<CoreOption>,
}

/// A stored core this device cannot use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnavailableCore {
    pub id: String,
    /// The id again when this version does not know the core.
    pub display_name: String,
}

/// One core a system can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreOption {
    pub core_id: &'static str,
    pub display_name: &'static str,
    pub is_default: bool,
    pub experimental: bool,
    /// May be chosen on this device (a core not downloaded yet may).
    pub available: bool,
}

/// Systems with a choice of cores, in display order.
#[tauri::command]
pub async fn get_core_choices(app: AppHandle) -> CommandResult<Vec<SystemCoreChoice>> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let data_root = &state.paths.data_root;
        Ok(if cfg!(mobile) {
            mobile_core_choices(data_root)
        } else {
            core_choices_in(data_root, &bundled_core_dirs())
        })
    })
    .await
}

/// Stores `core_id` as the core of `system_id`; "Default" sends the default core's id.
#[tauri::command]
pub async fn set_core_choice(
    app: AppHandle,
    system_id: String,
    core_id: String,
) -> CommandResult<()> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let data_root = &state.paths.data_root;
        while_choices_are_idle(&app.ctx(), || {
            if cfg!(mobile) {
                store_mobile_choice(data_root, &system_id, &core_id)
            } else {
                store_choice(data_root, &bundled_core_dirs(), &system_id, &core_id)
            }
        })?;
        tracing::info!(system_id, core_id, "core chosen");
        spawn_sync_after_choice(app.clone());
        Ok(())
    })
    .await
}

/// A core and whether this device can use it.
type OfferedCore = (&'static CoreSpec, bool);

fn core_choices_in(data_root: &Path, bundled_dirs: &[PathBuf]) -> Vec<SystemCoreChoice> {
    choices_from(data_root, |system| {
        let cores = cores_for_system(system.id).into_iter();
        cores
            .map(|core| (core, is_usable_in(bundled_dirs, core)))
            .collect()
    })
}

/// The mobile app offers what it ships and nothing else.
fn mobile_core_choices(data_root: &Path) -> Vec<SystemCoreChoice> {
    choices_from(data_root, |system| {
        let cores = mobile_cores_for_system(system.id).into_iter();
        cores.map(|core| (core, true)).collect()
    })
}

fn choices_from(
    data_root: &Path,
    cores_of: impl Fn(&SystemSpec) -> Vec<OfferedCore>,
) -> Vec<SystemCoreChoice> {
    DISPLAY_ORDER
        .iter()
        .filter_map(|system| system_choice(data_root, system, &cores_of(system)))
        .filter(|choice| choice.options.len() >= 2 || choice.unavailable.is_some())
        .collect()
}

/// `cores`: our core first; `None` when there is none (system not on this platform).
fn system_choice(
    data_root: &Path,
    system: &'static SystemSpec,
    cores: &[OfferedCore],
) -> Option<SystemCoreChoice> {
    let usable = |wanted: &CoreSpec| cores.iter().any(|(core, ok)| core.id == wanted.id && *ok);
    let specs: Vec<_> = cores.iter().map(|(core, _)| *core).collect();
    let default = default_core_of(&specs, usable)?;
    let resolution = resolve_choice(data_root, system.id, default, usable);
    let options = cores.iter().map(|&(core, available)| CoreOption {
        core_id: core.id,
        display_name: core.display_name,
        is_default: core.id == default.id,
        experimental: core.experimental,
        available,
    });
    Some(SystemCoreChoice {
        system_id: system.id,
        system_name: system.display_name,
        stored_core_id: config_layers::read_core_choice(data_root, system.id),
        effective_core_id: resolution.core.id,
        unavailable: resolution.fallback.map(|fallback| UnavailableCore {
            display_name: fallback.wanted_label(),
            id: fallback.wanted_id,
        }),
        options: options.collect(),
    })
}

fn store_choice(
    data_root: &Path,
    bundled_dirs: &[PathBuf],
    system_id: &str,
    core_id: &str,
) -> CommandResult<()> {
    let usable = |core: &CoreSpec| is_usable_in(bundled_dirs, core);
    store_usable_choice(data_root, system_id, core_id, usable)
}

fn store_mobile_choice(data_root: &Path, system_id: &str, core_id: &str) -> CommandResult<()> {
    let shipped = mobile_cores_for_system(system_id);
    let usable = |core: &CoreSpec| shipped.iter().any(|own| own.id == core.id);
    store_usable_choice(data_root, system_id, core_id, usable)
}

/// Only a registry core that plays the system and is usable here is ever written.
fn store_usable_choice(
    data_root: &Path,
    system_id: &str,
    core_id: &str,
    usable: impl Fn(&CoreSpec) -> bool,
) -> CommandResult<()> {
    let core = core_by_id(core_id)?;
    if !core.systems.contains(&system_id) {
        return Err(CommandError::invalid(format!(
            "The {} core does not play \"{system_id}\" games.",
            core.display_name
        )));
    }
    if !usable(core) {
        return Err(CommandError::invalid(format!(
            "The {} core is not available on this device.",
            core.display_name
        )));
    }
    config_layers::write_core_choice(data_root, system_id, core.id)
        .map_err(|err| CommandError::new("storage", format!("Cannot save the core choice: {err}")))
}

#[cfg(test)]
#[path = "core_choice_commands_tests.rs"]
mod tests;
