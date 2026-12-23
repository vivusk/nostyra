//! Named groups of systems that other crates branch on, kept here so no crate
//! outside the registry hard-codes a system id (literal gate).

use crate::{
    SystemSpec, ATARI2600, ATARI7800, GB, GBA, GBC, GENESIS, GG, LYNX, NES, PSX, SG1000, SMS, SNES,
};

/// Systems supported by the Android launcher.
pub const ANDROID_SYSTEMS: &[&SystemSpec] = &[
    &NES, &SNES, &GB, &GBC, &GBA, &GENESIS, &SMS, &GG, &SG1000, &ATARI2600, &ATARI7800, &LYNX, &PSX,
];

/// The bundled Android core's library ID and display name.
pub fn android_core(system_id: &str) -> Option<(&'static str, &'static str)> {
    bundled(ANDROID_SYSTEMS, system_id)
}

/// Candidate systems bundled for iOS.
pub const IOS_SYSTEMS: &[&SystemSpec] = ANDROID_SYSTEMS;

/// ID and display name of the bundled iOS core.
pub fn ios_core(system_id: &str) -> Option<(&'static str, &'static str)> {
    bundled(IOS_SYSTEMS, system_id)
}
/// Framework ID for a supported system.
pub fn ios_core_id(system_id: &str) -> Option<&'static str> {
    ios_core(system_id).map(|(id, _)| id)
}
/// Whether this system is playable on iOS.
pub fn plays_on_ios(system_id: &str) -> bool {
    ios_core_id(system_id).is_some()
}

fn bundled(systems: &[&SystemSpec], system_id: &str) -> Option<(&'static str, &'static str)> {
    let system = systems.iter().find(|system| system.id == system_id)?;
    let core = crate::core(system.default_core_id)?;
    Some((core.id, core.display_name))
}

/// The linked libretro library shipped for this system in the Android app.
pub fn android_core_id(system_id: &str) -> Option<&'static str> {
    android_core(system_id).map(|(id, _)| id)
}

/// Port device for an Android core that can switch to analog during play.
pub fn mobile_analog_pad_device(core_id: &str) -> Option<u32> {
    // PCSX ReARMed advertises DualShock as RETRO_DEVICE_SUBCLASS(ANALOG, 1).
    (core_id == PSX.default_core_id).then_some((2 << 8) | 5)
}

/// Android overrides for the bundled core, applied after its shared options.
pub fn mobile_core_options(core_id: &str) -> &'static [(&'static str, &'static str)] {
    if core_id == PSX.default_core_id {
        &[("pcsx_rearmed_analog_combo", "l3+r3")]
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
    SNES.default_core_id == core_id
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

/// Android cores that use the desktop slot layout and serialization format.
pub fn mobile_core_shares_states(core_id: &str) -> bool {
    core_id == SNES.default_core_id || core_id == GENESIS.default_core_id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system_specs::system;

    #[test]
    fn ios_core_mapping() {
        for system in IOS_SYSTEMS {
            assert!(plays_on_ios(system.id));
            assert_eq!(ios_core_id(system.id), Some(system.default_core_id));
        }
        assert!(!plays_on_ios(crate::PSP.id));
    }
    #[test]
    fn android_rewind_is_snes_only() {
        for system in ANDROID_SYSTEMS {
            assert_eq!(
                mobile_core_shares_states(android_core_id(system.id).unwrap()),
                [SNES.id, GENESIS.id, SMS.id, GG.id, SG1000.id].contains(&system.id)
            );
            assert_eq!(mobile_rewinds(system.id), system.id == SNES.id);
            assert_eq!(
                mobile_core_rewinds(android_core_id(system.id).unwrap()),
                system.id == SNES.id,
            );
        }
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
        assert_eq!(android_core_id(crate::PSP.id), None);
        assert!(ANDROID_SYSTEMS
            .iter()
            .all(|system| android_core(system.id).is_some()));
    }

    #[test]
    fn android_dualshock_is_specific_to_pcsx_rearmed() {
        let core = android_core_id(PSX.id).unwrap();
        assert_eq!(mobile_analog_pad_device(core), Some(517));
        assert_eq!(
            mobile_core_options(core),
            &[("pcsx_rearmed_analog_combo", "l3+r3")]
        );
        for core in [NES.default_core_id, GENESIS.default_core_id] {
            assert_eq!(mobile_analog_pad_device(core), None);
            assert!(mobile_core_options(core).is_empty());
        }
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
