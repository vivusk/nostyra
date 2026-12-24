//! The core a guest runs (M20): the host's, whatever this device has chosen in Settings.
//! Both sides of a session must run the same core, so a core that cannot be used here is
//! refused before the game window opens, not at the runner's handshake. Messages name
//! cores and versions only (never the room, its code or a peer).

use std::path::{Path, PathBuf};

use netplay_session::room_api_types::GameHint;
use system_catalog::{CoreSource, CoreSpec};

use crate::command_error::{CommandError, CommandResult};
use crate::commands::core_resolution::{
    available_core, installed_core, installed_core_for_platform, CoreResolution,
};
use crate::commands::netplay_eligibility_view::registry_precheck;
use crate::commands::netplay_room_api::NETPLAY_ERROR_KIND;

/// The host's core for the local game of `platform_id`, ready to run on this device.
/// `version_here` gives a core's version on this device.
pub fn host_core(
    hint: &GameHint,
    platform_id: &str,
    cores_dir: &Path,
    version_here: impl FnOnce(&CoreSpec) -> CommandResult<Option<String>>,
) -> CommandResult<&'static CoreSpec> {
    let library = |spec: &CoreSpec| available_core(spec, cores_dir);
    host_core_with(hint, platform_id, library, version_here)
}

/// [`host_core`] with the lookup of a core's library.
fn host_core_with(
    hint: &GameHint,
    platform_id: &str,
    library: impl FnOnce(&CoreSpec) -> Option<PathBuf>,
    version_here: impl FnOnce(&CoreSpec) -> CommandResult<Option<String>>,
) -> CommandResult<&'static CoreSpec> {
    let known = system_catalog::core(&hint.core_id);
    let unusable = || {
        let name = known.map_or(hint.core_id.as_str(), |spec| spec.display_name);
        refused(format!(
            "The host plays with {name}. This device cannot use that core."
        ))
    };
    let spec = known
        .filter(|spec| spec.systems.contains(&platform_id))
        .ok_or_else(unusable)?;
    registry_precheck(spec, platform_id)?;
    match (library(spec), spec.source) {
        (None, CoreSource::Buildbot) => Err(CommandError {
            // The guest may have chosen another core: say whose choice this is.
            message: format!(
                "The host plays with {}. Install it from Settings → Emulator cores, then join again.",
                spec.display_name
            ),
            ..CommandError::core_missing(spec, platform_id)
        }),
        (None, CoreSource::Bundled) => Err(unusable()),
        // The handshake compares the versions of downloaded cores.
        (Some(_), CoreSource::Buildbot) => Ok(spec),
        (Some(_), CoreSource::Bundled) => {
            let here = version_here(spec)?.unwrap_or_default();
            if here == hint.core_version {
                return Ok(spec);
            }
            Err(refused(format!(
                "The host uses {name} {host}, this device has {here}. \
                 Install the same Nostyra version on both devices.",
                name = spec.display_name,
                host = hint.core_version,
            )))
        }
    }
}

/// The core of a session and its library: `host_core` for a guest, else the one chosen
/// for the system. A guest's session does not read the choice, so it reports no fallback.
pub fn session_core(
    host_core: Option<&'static CoreSpec>,
    data_root: &Path,
    cores_dir: &Path,
    platform_id: &str,
) -> CommandResult<(CoreResolution, PathBuf)> {
    let Some(core) = host_core else {
        return installed_core_for_platform(data_root, cores_dir, platform_id);
    };
    let library = installed_core(core, cores_dir, platform_id)?;
    let resolution = CoreResolution {
        core,
        fallback: None,
    };
    Ok((resolution, library))
}

fn refused(message: String) -> CommandError {
    CommandError::new(NETPLAY_ERROR_KIND, message)
}

#[cfg(test)]
#[path = "netplay_guest_core_tests.rs"]
mod tests;
