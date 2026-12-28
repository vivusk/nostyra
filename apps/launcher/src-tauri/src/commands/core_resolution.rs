//! Which libretro core plays a game: the one the user chose for the game's system
//! (`config_layers::read_core_choice`), else the default core: ours, or the system's
//! standard one in a copy of the app without ours. Every place
//! that needs "the core of this game" asks [`chosen_core_for_platform`]. No core or
//! system is named in launcher code; adding a system only touches the registry.
//!
//! Resolving only reads: a choice this device cannot honour stays stored, the default
//! core plays and [`CoreResolution::fallback`] says why.

use std::path::{Path, PathBuf};

use serde::Serialize;
use storage_db::Connection;
use system_catalog::{CoreSource, CoreSpec};

use crate::bundled_core_path::{bundled_core_dirs, bundled_core_in, bundled_core_path};
use crate::command_error::{CommandError, CommandResult};
use crate::mobile_platform_catalog::chosen_mobile_core;

/// The core that plays a system on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreResolution {
    pub core: &'static CoreSpec,
    /// Set when the user chose another core that cannot be used here.
    pub fallback: Option<CoreFallback>,
}

impl CoreResolution {
    /// `core` plays as asked.
    fn of(core: &'static CoreSpec) -> Self {
        Self {
            core,
            fallback: None,
        }
    }
}

/// The chosen core that cannot be used, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreFallback {
    /// The stored id as it is.
    pub wanted_id: String,
    /// Display name of a core this version knows.
    pub wanted_name: Option<&'static str>,
    pub reason: CoreFallbackReason,
}

impl CoreFallback {
    /// The wanted core for the user: its name, else the stored id.
    pub fn wanted_label(&self) -> String {
        self.wanted_name
            .map_or_else(|| self.wanted_id.clone(), str::to_owned)
    }
}

/// Why a chosen core cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CoreFallbackReason {
    /// Not in the registry (chosen with a newer version).
    Unknown,
    /// A known core that does not play this system.
    NotForSystem,
    /// This copy of the app does not contain the core.
    FileMissing,
}

/// The core that plays when the user chose none: the first of `cores` that can be used
/// here. A build without our cores still plays with the standard ones.
pub(super) fn default_core_of(
    cores: &[&'static CoreSpec],
    usable: impl Fn(&CoreSpec) -> bool,
) -> Option<&'static CoreSpec> {
    let mut here = cores.iter().filter(|core| usable(core));
    here.next().or(cores.first()).copied()
}

/// [`default_core_of`] a system; `invalid` for a platform outside the registry.
fn default_core_for_platform(
    platform_id: &str,
    usable: impl Fn(&CoreSpec) -> bool,
) -> CommandResult<&'static CoreSpec> {
    let cores = system_catalog::cores_for_system(platform_id);
    default_core_of(&cores, usable).ok_or_else(|| {
        CommandError::invalid(format!("No emulator core plays \"{platform_id}\" games."))
    })
}

/// A registry core by id (`invalid` otherwise: the UI never sends free text here).
pub fn core_by_id(core_id: &str) -> CommandResult<&'static CoreSpec> {
    system_catalog::core(core_id)
        .ok_or_else(|| CommandError::invalid(format!("Unknown emulator core \"{core_id}\".")))
}

/// The core that plays `platform_id` games now; `invalid` for a platform outside the
/// registry. Read at each use, so a new choice counts from the next Play on.
pub fn chosen_core_for_platform(
    data_root: &Path,
    platform_id: &str,
) -> CommandResult<CoreResolution> {
    if cfg!(mobile) {
        // A system the mobile app cannot play still has files made on other devices.
        return match chosen_mobile_core(data_root, platform_id) {
            Some(resolution) => Ok(resolution),
            None => default_core_for_platform(platform_id, |_| true).map(CoreResolution::of),
        };
    }
    chosen_core_in(data_root, &bundled_core_dirs(), platform_id)
}

/// [`chosen_core_for_platform`] with the folders that hold the bundled cores.
pub(crate) fn chosen_core_in(
    data_root: &Path,
    bundled_dirs: &[PathBuf],
    platform_id: &str,
) -> CommandResult<CoreResolution> {
    let usable = |core: &CoreSpec| is_usable_in(bundled_dirs, core);
    let default = default_core_for_platform(platform_id, usable)?;
    Ok(resolve_choice(data_root, platform_id, default, usable))
}

/// The stored choice for `platform_id`, or `default` when there is none or this device
/// cannot use it (`usable`).
pub(crate) fn resolve_choice(
    data_root: &Path,
    platform_id: &str,
    default: &'static CoreSpec,
    usable: impl Fn(&CoreSpec) -> bool,
) -> CoreResolution {
    let Some(wanted_id) = config_layers::read_core_choice(data_root, platform_id) else {
        return CoreResolution::of(default);
    };
    let wanted = system_catalog::core(&wanted_id);
    let reason = match wanted {
        None => CoreFallbackReason::Unknown,
        Some(spec) if !spec.systems.contains(&platform_id) => CoreFallbackReason::NotForSystem,
        Some(spec) if !usable(spec) => CoreFallbackReason::FileMissing,
        Some(core) => return CoreResolution::of(core),
    };
    CoreResolution {
        core: default,
        fallback: Some(CoreFallback {
            wanted_id,
            wanted_name: wanted.map(|spec| spec.display_name),
            reason,
        }),
    }
}

/// Whether the user may choose `spec` on this device: a downloadable core always (a
/// missing one is offered on Play), a bundled one when this copy of the app has it.
pub(super) fn is_usable_in(bundled_dirs: &[PathBuf], spec: &CoreSpec) -> bool {
    match spec.source {
        CoreSource::Buildbot => true,
        CoreSource::Bundled => bundled_core_in(bundled_dirs, spec).is_some(),
    }
}

/// The library file of `spec` on this device, downloaded or shipped with the app.
pub fn available_core(spec: &CoreSpec, cores_dir: &Path) -> Option<PathBuf> {
    match spec.source {
        CoreSource::Buildbot => core_manager::installed_core(cores_dir, spec.id),
        CoreSource::Bundled => bundled_core_path(spec),
    }
}

/// The core that plays `platform_id` games now and its library ([`installed_core`]).
pub fn installed_core_for_platform(
    data_root: &Path,
    cores_dir: &Path,
    platform_id: &str,
) -> CommandResult<(CoreResolution, PathBuf)> {
    let resolution = chosen_core_for_platform(data_root, platform_id)?;
    let library = installed_core(resolution.core, cores_dir, platform_id)?;
    Ok((resolution, library))
}

/// The library of `core`, or a `core_missing` error carrying the core id (the UI offers
/// to download it; never for a bundled core).
pub fn installed_core(
    core: &'static CoreSpec,
    cores_dir: &Path,
    platform_id: &str,
) -> CommandResult<PathBuf> {
    match (available_core(core, cores_dir), core.source) {
        (Some(path), _) => Ok(path),
        (None, CoreSource::Buildbot) => Err(CommandError::core_missing(core, platform_id)),
        // Only when the file went away since it was resolved.
        (None, CoreSource::Bundled) => Err(CommandError::new(
            "core",
            format!("The {} core is missing from this app.", core.display_name),
        )),
    }
}

/// Version of `spec` on this device: a bundled core is built with the app and shares
/// its version, a downloaded one has it in its download record (`None` = unknown).
pub fn core_version(conn: &Connection, spec: &CoreSpec) -> CommandResult<Option<String>> {
    match spec.source {
        CoreSource::Bundled => Ok(Some(env!("CARGO_PKG_VERSION").to_owned())),
        CoreSource::Buildbot => {
            Ok(storage_db::get_installed_core(conn, spec.id)?.and_then(|record| record.version))
        }
    }
}

#[cfg(test)]
#[path = "core_resolution_tests.rs"]
pub(crate) mod tests;
