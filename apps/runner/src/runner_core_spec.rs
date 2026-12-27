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
    use ipc_protocol::{
        CARD_FILE_ENDINGS, CONTENT_EEPROM_FILE_NAME, OWN_CLOCK_FILE_NAME, OWN_CORE_STATE_PREFIX,
        OWN_GAMECUBE_CARD_FILE_NAME, OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME,
        SECOND_CARD_FILE_NAME,
    };
    use system_catalog::{
        CoreSource, MemoryCardSlot, CORES, GB, GBA, LYNX, NOSTYRA_DREAMCAST, NOSTYRA_GAMECUBE,
        NOSTYRA_LYNX, NOSTYRA_NES, NOSTYRA_PS2, NOSTYRA_PSX, NOSTYRA_SNES, PS2, PSX, SNES, WII,
    };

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
        assert_eq!(id(&PSX, "libnostyra_psx_libretro.dylib"), "nostyra_psx");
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

    /// Likewise the save files the backup before a core switch and cloud sync know.
    #[test]
    fn save_file_names_are_the_shared_ones() {
        assert_eq!(NOSTYRA_SNES.rtc_file, Some(OWN_CLOCK_FILE_NAME));
        assert_eq!(NOSTYRA_LYNX.save_ram_file, Some(CONTENT_EEPROM_FILE_NAME));
        for core in CORES {
            let named = core.save_ram_file.is_some() || core.rtc_file.is_some();
            assert!(!named || [NOSTYRA_SNES.id, NOSTYRA_LYNX.id].contains(&core.id));
            assert_eq!(core.save_ram_mirror.is_some(), core.id == NOSTYRA_NES.id);
            let has_card_files = !core.card_file_endings.is_empty();
            assert_eq!(has_card_files, core.id == NOSTYRA_DREAMCAST.id);
            for slot in core.memory_cards {
                if let MemoryCardSlot::CoreFile(name) = slot {
                    assert_eq!(*name, SECOND_CARD_FILE_NAME, "{}", core.id);
                }
            }
        }
        assert_eq!(NOSTYRA_PSX.visible_save_file, Some(SECOND_CARD_FILE_NAME));
        let card = NOSTYRA_GAMECUBE.visible_save_file;
        assert_eq!(card, Some(OWN_GAMECUBE_CARD_FILE_NAME));
        let saves = NOSTYRA_GAMECUBE.visible_save_file_on(WII.id);
        assert_eq!(saves, Some(OWN_WII_SAVES_FILE_NAME));
        let card = NOSTYRA_PS2.visible_save_file_on(PS2.id);
        assert_eq!(card, Some(OWN_PS2_CARD_FILE_NAME));
        assert_eq!(NOSTYRA_DREAMCAST.card_file_endings, CARD_FILE_ENDINGS);
    }
}
