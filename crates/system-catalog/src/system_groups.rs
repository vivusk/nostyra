//! Named groups of systems that other crates branch on, kept here so no crate
//! outside the registry hard-codes a system id (literal gate).

use crate::{
    system_specs::AnalogSticks, CoreSource, CoreSpec, SystemSpec, ATARI2600, ATARI7800, DREAMCAST,
    GB, GBA, GBC, GC, GENESIS, GG, LYNX, NDS, NES, NINTENDO_64, NOSTYRA_ATARI, NOSTYRA_DREAMCAST,
    NOSTYRA_GAMECUBE, NOSTYRA_GB, NOSTYRA_GBA, NOSTYRA_LYNX, NOSTYRA_N64, NOSTYRA_NDS, NOSTYRA_NES,
    NOSTYRA_PSP, NOSTYRA_PSX, NOSTYRA_SEGA, NOSTYRA_SNES, PSP, PSX, SG1000, SMS, SNES,
};

/// Systems supported by the Android launcher. The last one is not on iOS.
pub const ANDROID_SYSTEMS: &[&SystemSpec] = &[
    &NES,
    &SNES,
    &GB,
    &GBC,
    &GBA,
    &GENESIS,
    &SMS,
    &GG,
    &SG1000,
    &ATARI2600,
    &ATARI7800,
    &LYNX,
    &PSX,
    &NDS,
    &NINTENDO_64,
    &DREAMCAST,
    &PSP,
    &GC,
];

/// Systems whose default core is not on phones: ours is the only one there.
const MOBILE_OWN_CORE_ONLY: &[&SystemSpec] = &[&NDS, &NINTENDO_64, &DREAMCAST, &PSP, &GC];

/// Our own cores shipped with the Android app: beside the default ones, or alone. The last one
/// is not on iOS.
pub const ANDROID_OWN_CORES: &[&CoreSpec] = &[
    &NOSTYRA_SNES,
    &NOSTYRA_NES,
    &NOSTYRA_GB,
    &NOSTYRA_GBA,
    &NOSTYRA_SEGA,
    &NOSTYRA_ATARI,
    &NOSTYRA_LYNX,
    &NOSTYRA_PSX,
    &NOSTYRA_NDS,
    &NOSTYRA_N64,
    &NOSTYRA_DREAMCAST,
    &NOSTYRA_PSP,
    &NOSTYRA_GAMECUBE,
];

/// Every core the Android app has for this system, the one that plays without a choice first
/// (empty: the system is not on Android).
pub fn android_cores_for_system(system_id: &str) -> Vec<&'static CoreSpec> {
    cores_shipped(ANDROID_SYSTEMS, ANDROID_OWN_CORES, system_id)
}

/// Our core for this system on phones and in browsers: not what only the desktop app has (Wii
/// and PlayStation 2).
pub fn own_core_beyond_desktop(system_id: &str) -> Option<&'static CoreSpec> {
    let mut cores = android_cores_for_system(system_id).into_iter();
    cores.find(|core| core.source == CoreSource::Bundled)
}

/// Library ID and display name of the Android core that plays without a choice.
pub fn android_core(system_id: &str) -> Option<(&'static str, &'static str)> {
    first_shipped(android_cores_for_system(system_id))
}

/// Candidate systems bundled for iOS: not the GameCube, whose core has to translate code.
pub const IOS_SYSTEMS: &[&SystemSpec] = all_but_the_last(ANDROID_SYSTEMS);

/// Our own cores shipped with the iOS app: beside the default ones, or alone.
pub const IOS_OWN_CORES: &[&CoreSpec] = all_but_the_last(ANDROID_OWN_CORES);

const fn all_but_the_last<T>(all: &[T]) -> &[T] {
    match all.split_last() {
        Some((_, others)) => others,
        None => all,
    }
}

/// Every core the iOS app has for this system, the one that plays without a choice first.
pub fn ios_cores_for_system(system_id: &str) -> Vec<&'static CoreSpec> {
    cores_shipped(IOS_SYSTEMS, IOS_OWN_CORES, system_id)
}

/// ID and display name of the iOS core that plays without a choice.
pub fn ios_core(system_id: &str) -> Option<(&'static str, &'static str)> {
    first_shipped(ios_cores_for_system(system_id))
}
/// Framework ID for a supported system.
pub fn ios_core_id(system_id: &str) -> Option<&'static str> {
    ios_core(system_id).map(|(id, _)| id)
}
/// Whether this system is playable on iOS.
pub fn plays_on_ios(system_id: &str) -> bool {
    ios_core_id(system_id).is_some()
}

fn first_shipped(cores: Vec<&'static CoreSpec>) -> Option<(&'static str, &'static str)> {
    cores.first().map(|core| (core.id, core.display_name))
}

fn cores_shipped(
    systems: &[&SystemSpec],
    own_cores: &[&'static CoreSpec],
    system_id: &str,
) -> Vec<&'static CoreSpec> {
    let Some(system) = systems.iter().find(|system| system.id == system_id) else {
        return Vec::new();
    };
    let own_only = MOBILE_OWN_CORE_ONLY.iter().any(|own| own.id == system_id);
    let default = crate::core(system.default_core_id).filter(|_| !own_only);
    let own = own_cores.iter().copied();
    let own = own.filter(|core| core.systems.contains(&system_id));
    default.into_iter().chain(own).collect()
}

/// The linked libretro library shipped for this system in the Android app.
pub fn android_core_id(system_id: &str) -> Option<&'static str> {
    android_core(system_id).map(|(id, _)| id)
}

/// Port device that turns the sticks on, for a core with an analog switch on phones.
pub fn mobile_analog_pad_device(core_id: &str) -> Option<u32> {
    // RETRO_DEVICE_SUBCLASS(ANALOG, 1): the DualShock of both PlayStation cores.
    (core_id == PSX.default_core_id || core_id == NOSTYRA_PSX.id).then_some((2 << 8) | 5)
}

/// Whether the core only plugs that pad in and then waits for L3 + R3
/// (`mobile_core_options`) to turn the sticks on. To our core they are buttons of the game.
pub fn mobile_analog_pad_needs_chord(core_id: &str) -> bool {
    core_id == PSX.default_core_id
}

/// Whether the sticks of a phone's pad always reach this core: it reads them without a switch.
pub fn mobile_sticks_always_on(core_id: &str) -> bool {
    let reads_sticks = |id: &str| {
        crate::system(id).is_some_and(|system| system.analog_sticks != AnalogSticks::None)
    };
    mobile_analog_pad_device(core_id).is_none()
        && crate::core(core_id).is_some_and(|core| core.systems.iter().any(|id| reads_sticks(id)))
}

/// Core options for phones, applied after the core's shared options.
pub fn mobile_core_options(core_id: &str) -> &'static [(&'static str, &'static str)] {
    if core_id == PSX.default_core_id {
        &[("pcsx_rearmed_analog_combo", "l3+r3")]
    } else if core_id == NOSTYRA_PSX.id {
        // As on computers without any setting: no BIOS file is needed, and the game turns
        // the sticks on itself unless the player does.
        &[
            ("nostyra_psx_bios", "built-in"),
            ("nostyra_psx_controllers", "dualshock"),
        ]
    } else if core_id == NOSTYRA_NDS.id {
        // The game screen lays out both screens itself and takes the lower half for the pen.
        &[("nostyra_nds_swap_screens", "disabled")]
    } else {
        &[]
    }
}

/// Whether the Android touch UI offers a rewind history for this system.
pub fn mobile_rewinds(system_id: &str) -> bool {
    system_id == SNES.id
}

/// Whether the bundled Android core can back a rewind session.
pub fn mobile_core_rewinds(core_id: &str) -> bool {
    core_id == SNES.default_core_id || core_id == NOSTYRA_SNES.id
}

/// Whether the Android app ships a core for this system.
pub fn plays_on_android(system_id: &str) -> bool {
    android_core_id(system_id).is_some()
}

/// Systems whose games may be listed and played from a single-ROM `.zip` (opt-in
/// ZIP scanning, PR #1): cartridge systems whose core loads the inner ROM bytes (or,
/// for Handy, the extracted file). Atari members need a named extension: a zipped
/// `.bin` is never DAT-gated (it classifies as before M17).
pub const ZIP_ARCHIVE_SYSTEMS: [&str; 10] = [
    "nes",
    "snes",
    "gba",
    "genesis",
    "sms",
    "gg",
    "sg1000",
    "atari2600",
    "atari7800",
    "lynx",
];

/// Systems with large save states (tens to hundreds of MiB): the runner saves the
/// periodic resume point less often on them.
pub const LARGE_STATE_SYSTEMS: [&str; 5] = ["psp", "dreamcast", "ps2", "gc", "wii"];

/// Whether a single-ROM `.zip` of `system_id` can be listed and played.
pub fn plays_from_zip_archive(system_id: &str) -> bool {
    ZIP_ARCHIVE_SYSTEMS.contains(&system_id)
}

/// Whether `system_id` has large save states (see [`LARGE_STATE_SYSTEMS`]).
pub fn has_large_states(system_id: &str) -> bool {
    LARGE_STATE_SYSTEMS.contains(&system_id)
}

/// Mobile cores that use the desktop slot layout and serialization format. Ours do on
/// every platform; their file names carry `CoreSpec::state_stem_prefix`.
pub fn mobile_core_shares_states(core_id: &str) -> bool {
    core_id == SNES.default_core_id
        || core_id == GENESIS.default_core_id
        || crate::core(core_id).is_some_and(|core| core.source == CoreSource::Bundled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{system_specs::system, CORES};

    #[test]
    fn ios_core_mapping() {
        for system in IOS_SYSTEMS {
            assert!(plays_on_ios(system.id));
            let core = match system.id {
                id if id == NDS.id => NOSTYRA_NDS.id,
                id if id == NINTENDO_64.id => NOSTYRA_N64.id,
                id if id == DREAMCAST.id => NOSTYRA_DREAMCAST.id,
                id if id == PSP.id => NOSTYRA_PSP.id,
                _ => system.default_core_id,
            };
            assert_eq!(ios_core_id(system.id), Some(core));
            assert_eq!(android_core_id(system.id), Some(core));
        }
        assert!(!plays_on_ios(crate::PS2.id));
    }

    #[test]
    fn wii_and_ps2_have_a_core_of_ours_on_the_desktop_only() {
        for system in [crate::WII, crate::PS2] {
            let own = crate::cores_for_system(system.id)
                .into_iter()
                .filter(|core| core.source == CoreSource::Bundled);
            assert_eq!(own.count(), 1, "{}", system.id);
            assert_eq!(own_core_beyond_desktop(system.id), None);
        }
        for core in ANDROID_OWN_CORES {
            let beyond = own_core_beyond_desktop(core.systems[0]);
            assert_eq!(beyond.map(|own| own.id), Some(core.id));
        }
    }

    #[test]
    fn only_android_has_the_gamecube() {
        assert_eq!(android_core_id(GC.id), Some(NOSTYRA_GAMECUBE.id));
        assert!(!plays_on_ios(GC.id));
        assert!(!plays_on_android(crate::WII.id));
        assert_eq!(IOS_SYSTEMS.len() + 1, ANDROID_SYSTEMS.len());
        assert_eq!(IOS_OWN_CORES.len() + 1, ANDROID_OWN_CORES.len());
        for core in IOS_OWN_CORES {
            assert_ne!(core.id, NOSTYRA_GAMECUBE.id);
        }
    }
    #[test]
    fn android_rewind_is_snes_only() {
        for system in ANDROID_SYSTEMS {
            assert_eq!(
                mobile_core_shares_states(android_core_id(system.id).unwrap()),
                [
                    SNES.id,
                    GENESIS.id,
                    SMS.id,
                    GG.id,
                    SG1000.id,
                    NDS.id,
                    NINTENDO_64.id,
                    DREAMCAST.id,
                    PSP.id,
                    GC.id
                ]
                .contains(&system.id)
            );
            assert_eq!(mobile_rewinds(system.id), system.id == SNES.id);
            assert_eq!(
                mobile_core_rewinds(android_core_id(system.id).unwrap()),
                system.id == SNES.id,
            );
        }
    }

    #[test]
    fn mobile_apps_offer_our_cores_after_the_default_one() {
        type CoresOf = fn(&str) -> Vec<&'static CoreSpec>;
        let apps: [(_, CoresOf); 2] = [
            (ANDROID_SYSTEMS, android_cores_for_system),
            (IOS_SYSTEMS, ios_cores_for_system),
        ];
        for (systems, cores_of) in apps {
            let ids = |system: &str| -> Vec<&str> {
                cores_of(system).iter().map(|core| core.id).collect()
            };
            for system in systems {
                let mut shipped = ids(system.id);
                if !MOBILE_OWN_CORE_ONLY.contains(system) {
                    assert_eq!(shipped.remove(0), system.default_core_id);
                }
                let own = CORES.iter().filter(|core| {
                    core.source == CoreSource::Bundled && core.systems.contains(&system.id)
                });
                let own: Vec<&str> = own.map(|core| core.id).collect();
                assert_eq!(shipped, own, "{}", system.id);
                assert_eq!(own.len(), 1, "{}", system.id);
            }
            assert!(ids(crate::PS2.id).is_empty());
        }
    }

    #[test]
    fn our_cores_share_states_and_only_the_snes_one_rewinds() {
        for core in ANDROID_OWN_CORES {
            assert!(mobile_core_shares_states(core.id), "{}", core.id);
            assert_eq!(mobile_core_rewinds(core.id), core.id == NOSTYRA_SNES.id);
        }
        assert!(!mobile_core_shares_states("no-such-core"));
    }

    #[test]
    fn android_uses_its_bundled_cores_for_sega() {
        assert_eq!(
            android_core(SNES.id),
            Some((SNES.default_core_id, "Snes9x"))
        );
        for system in [GENESIS, SMS, GG, SG1000] {
            assert_eq!(
                android_core(system.id),
                Some((GENESIS.default_core_id, "Genesis Plus GX"))
            );
        }
        assert_eq!(android_core_id(NES.id), Some(NES.default_core_id));
        assert_eq!(android_core_id(crate::PS2.id), None);
        assert!(ANDROID_SYSTEMS
            .iter()
            .all(|system| android_core(system.id).is_some()));
    }

    #[test]
    fn android_playstation_cores_have_an_analog_switch_of_their_own() {
        let core = android_core_id(PSX.id).unwrap();
        assert_eq!(mobile_analog_pad_device(core), Some(517));
        assert!(mobile_analog_pad_needs_chord(core));
        assert_eq!(
            mobile_core_options(core),
            &[("pcsx_rearmed_analog_combo", "l3+r3")]
        );
        assert_eq!(mobile_analog_pad_device(NOSTYRA_PSX.id), Some(517));
        assert!(!mobile_analog_pad_needs_chord(NOSTYRA_PSX.id));
        assert_eq!(
            mobile_core_options(NOSTYRA_PSX.id),
            &[
                ("nostyra_psx_bios", "built-in"),
                ("nostyra_psx_controllers", "dualshock")
            ]
        );
        let others = CORES
            .iter()
            .filter(|core| !core.systems.contains(&PSX.id))
            .map(|core| core.id);
        for core in others {
            assert_eq!(mobile_analog_pad_device(core), None, "{core}");
            assert!(!mobile_analog_pad_needs_chord(core), "{core}");
            let has_options = !mobile_core_options(core).is_empty();
            assert_eq!(has_options, core == NOSTYRA_NDS.id, "{core}");
        }
    }

    #[test]
    fn mobile_sticks_need_no_switch_where_the_console_had_them() {
        for core in ANDROID_OWN_CORES {
            let has_sticks = [
                NOSTYRA_NDS.id,
                NOSTYRA_N64.id,
                NOSTYRA_DREAMCAST.id,
                NOSTYRA_PSP.id,
                NOSTYRA_GAMECUBE.id,
            ]
            .contains(&core.id);
            assert_eq!(mobile_sticks_always_on(core.id), has_sticks, "{}", core.id);
        }
        assert!(!mobile_sticks_always_on(PSX.default_core_id));
        assert!(!mobile_sticks_always_on("no-such-core"));
    }

    #[test]
    fn groups_name_registry_systems() {
        for id in ZIP_ARCHIVE_SYSTEMS.iter().chain(&LARGE_STATE_SYSTEMS) {
            assert!(system(id).is_some(), "{id}");
        }
        assert!(plays_from_zip_archive("snes") && !plays_from_zip_archive("gb"));
        assert!(plays_from_zip_archive("atari7800") && plays_from_zip_archive("lynx"));
        assert!(has_large_states("wii") && !has_large_states("snes"));
    }
}
