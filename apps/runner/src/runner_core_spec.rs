//! Which registry core the launch plays with: the one whose library file `--core`
//! names, so a system's other cores get their own rules (options, state size, state
//! file names …) and never those of its default core.

use std::path::Path;

use system_catalog::{core_for_library, resolve_core, CoreSpec, SystemSpec, CORE_DEFAULTS};

/// The registry core of `core_path` for `system`. A library file the registry does not
/// know (renamed by the user) gets the rules of the system's default core.
pub fn spec_for(system: &SystemSpec, core_path: &Path) -> &'static CoreSpec {
    let stem = core_path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some(core) = core_for_library(system.id, &stem) {
        return core;
    }
    // Every registry system has a default core; the bare defaults only satisfy the type.
    let core = resolve_core(system.id, None).unwrap_or(&CORE_DEFAULTS);
    tracing::warn!(file = %stem, rules = core.id, "unknown core file name");
    core
}

#[cfg(test)]
mod tests {
    use ipc_protocol::OWN_CORE_STATE_PREFIX;
    use system_catalog::{CoreSource, CORES, GB, GBA, LYNX, SNES};

    use super::*;

    fn id(system: &SystemSpec, file: &str) -> &'static str {
        spec_for(system, &Path::new("some/cores").join(file)).id
    }

    #[test]
    fn the_loaded_file_decides_not_the_system() {
        assert_eq!(id(&LYNX, "handy_libretro.dll"), "handy");
        assert_eq!(id(&LYNX, "libnostyra_lynx_libretro.dylib"), "nostyra_lynx");
        assert_eq!(id(&SNES, "nostyra_snes_libretro.dll"), "nostyra_snes");
        assert_eq!(id(&GB, "libnostyra_gb_libretro.so"), "nostyra_gb");
        assert_eq!(id(&GBA, "mgba_libretro.so"), "mgba");
    }

    #[test]
    fn unknown_file_names_get_the_default_core() {
        assert_eq!(id(&SNES, "my-snes9x-build.dylib"), "snes9x");
        assert_eq!(id(&SNES, "libnostyra_gb_libretro.dylib"), "snes9x");
        assert_eq!(id(&SNES, ""), "snes9x");
    }

    /// The registry cannot depend on `ipc-protocol`: both spell the prefix.
    #[test]
    fn own_cores_use_the_shared_state_prefix() {
        for core in CORES {
            let expected = match core.source {
                CoreSource::Bundled => OWN_CORE_STATE_PREFIX,
                CoreSource::Buildbot => "",
            };
            assert_eq!(core.state_stem_prefix, expected, "{}", core.id);
        }
    }
}
