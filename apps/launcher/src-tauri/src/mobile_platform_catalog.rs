//! Which systems and cores the mobile app has. Desktop tests exercise the Android
//! mapping.

use std::path::Path;

#[cfg(any(target_os = "android", all(not(mobile), test)))]
pub use system_catalog::ANDROID_SYSTEMS as MOBILE_SYSTEMS;
#[cfg(not(target_os = "ios"))]
pub use system_catalog::{
    android_core_id as mobile_core_id, android_cores_for_system as mobile_cores_for_system,
    plays_on_android as plays_on_mobile,
};
#[cfg(target_os = "ios")]
pub use system_catalog::{
    ios_core_id as mobile_core_id, ios_cores_for_system as mobile_cores_for_system,
    plays_on_ios as plays_on_mobile, IOS_SYSTEMS as MOBILE_SYSTEMS,
};

use crate::commands::core_resolution::{resolve_choice, CoreResolution};

/// The core that plays `system_id` games in the mobile app now: the user's choice when
/// this app ships it, else the default core with the reason. `None` for a system the
/// app does not play. Only reads: a choice made on another device stays stored.
pub fn chosen_mobile_core(data_root: &Path, system_id: &str) -> Option<CoreResolution> {
    let shipped = mobile_cores_for_system(system_id);
    let default = *shipped.first()?;
    let usable = |core: &system_catalog::CoreSpec| shipped.iter().any(|own| own.id == core.id);
    Some(resolve_choice(data_root, system_id, default, usable))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::core_resolution::CoreFallbackReason::{
        FileMissing, NotForSystem, Unknown,
    };
    use system_catalog::{core_for_system, NOSTYRA_NES, NOSTYRA_SNES};

    #[test]
    fn mobile_core_choice_resolves_without_writing() {
        let default = core_for_system("nes").unwrap();
        // A core of the registry that mobile does not ship, on a system it does play.
        let table = [
            (None, default.id, None),
            (Some(default.id), default.id, None),
            (Some(NOSTYRA_NES.id), NOSTYRA_NES.id, None),
            (Some("from_newer_app"), default.id, Some(Unknown)),
            (Some(NOSTYRA_SNES.id), default.id, Some(NotForSystem)),
        ];
        for (stored, plays, reason) in table {
            let data = tempfile::tempdir().unwrap();
            let file = data.path().join("config/core-choices/nes.json");
            if let Some(id) = stored {
                config_layers::write_core_choice(data.path(), "nes", id).unwrap();
            }
            let before = std::fs::read(&file).ok();
            let found = chosen_mobile_core(data.path(), "nes").unwrap();
            assert_eq!(found.core.id, plays, "{stored:?}");
            let fallback = found.fallback;
            assert_eq!(fallback.as_ref().map(|f| f.reason), reason, "{stored:?}");
            assert_eq!(
                fallback.map(|f| f.wanted_id),
                reason.and(stored.map(str::to_owned))
            );
            assert_eq!(std::fs::read(&file).ok(), before, "only read");
            assert_eq!(file.exists(), stored.is_some(), "nothing written");
        }
        // Known, plays the system, but not in this app.
        let data = tempfile::tempdir().unwrap();
        config_layers::write_core_choice(data.path(), "nes", NOSTYRA_NES.id).unwrap();
        let missing = resolve_choice(data.path(), "nes", default, |core| core.id == default.id);
        assert_eq!(missing.core.id, default.id);
        assert_eq!(missing.fallback.unwrap().reason, FileMissing);

        assert_eq!(
            chosen_mobile_core(data.path(), "psp"),
            None,
            "not on mobile"
        );
    }

    #[test]
    fn ios_uses_a_choice_it_ships_and_keeps_one_it_does_not() {
        for core in system_catalog::IOS_OWN_CORES {
            for system in core.systems {
                let shipped = system_catalog::ios_cores_for_system(system);
                let usable = |wanted: &system_catalog::CoreSpec| shipped.contains(&wanted);
                let data = tempfile::tempdir().unwrap();
                let choose = |id: &str| {
                    config_layers::write_core_choice(data.path(), system, id).unwrap();
                    resolve_choice(data.path(), system, shipped[0], usable)
                };
                let own = choose(core.id);
                assert_eq!((own.core.id, own.fallback), (core.id, None), "{system}");

                let other = choose("nostyra_from_newer_app");
                assert_eq!(other.core.id, shipped[0].id, "{system}");
                assert_eq!(other.fallback.unwrap().reason, Unknown);
                let stored = config_layers::read_core_choice(data.path(), system);
                assert_eq!(stored.as_deref(), Some("nostyra_from_newer_app"));
            }
        }
    }

    /// Android copies the names of games out of the package, file by file.
    #[test]
    fn android_installs_the_game_names_of_every_system() {
        let installer = include_str!(
            "../gen/android/app/src/main/java/com/nostyra/launcher/CatalogInstaller.kt"
        );
        for system in MOBILE_SYSTEMS {
            for file in [system.dat_file, system.metadat_file] {
                let line = format!("\"{file}\",");
                assert!(installer.contains(&line), "{file} in CatalogInstaller.kt");
            }
        }
    }
}
