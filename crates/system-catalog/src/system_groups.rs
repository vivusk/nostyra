//! Named groups of systems that other crates branch on, kept here so no crate
//! outside the registry hard-codes a system id (literal gate).

use crate::{
    SystemSpec, ATARI2600, ATARI7800, GB, GBA, GBC, GENESIS, GG, LYNX, NES, PSX, SG1000, SMS, SNES,
};

/// Systems supported by the Android launcher.
pub const ANDROID_SYSTEMS: &[&SystemSpec] = &[
    &NES, &SNES, &GB, &GBC, &GBA, &GENESIS, &SMS, &GG, &SG1000, &ATARI2600, &ATARI7800, &LYNX, &PSX,
];

const BLASTEM: &str = "blastem";

/// The bundled Android core's library ID and display name.
pub fn android_core(system_id: &str) -> Option<(&'static str, &'static str)> {
    let system = ANDROID_SYSTEMS
        .iter()
        .find(|system| system.id == system_id)?;
    Some(match system.id {
        "genesis" => (BLASTEM, "BlastEm"),
        "sms" | "gg" | "sg1000" => ("gearsystem", "Gearsystem"),
        _ => {
            let core = crate::core(system.default_core_id)?;
            (core.id, core.display_name)
        }
    })
}

/// The linked libretro library shipped for this system in the Android app.
pub fn android_core_id(system_id: &str) -> Option<&'static str> {
    android_core(system_id).map(|(id, _)| id)
}

/// For each core input ID, the RetroPad button used by the Android controls.
pub fn android_joypad_map(core_id: &str) -> Option<&'static [u8; 16]> {
    // Preserve the Genesis layout (Y/B/A = A/B/C, L/X/R = X/Y/Z) with BlastEm.
    (core_id == BLASTEM).then_some(&[1, 10, 2, 3, 4, 5, 6, 7, 0, 9, 11, 8, 12, 13, 14, 15])
}

/// Port device for an Android core that can switch to analog during play.
pub fn android_analog_pad_device(core_id: &str) -> Option<u32> {
    // PCSX ReARMed advertises DualShock as RETRO_DEVICE_SUBCLASS(ANALOG, 1).
    (core_id == PSX.default_core_id).then_some((2 << 8) | 5)
}

/// Android overrides for the bundled core, applied after its shared options.
pub fn android_core_options(core_id: &str) -> &'static [(&'static str, &'static str)] {
    if core_id == PSX.default_core_id {
        &[("pcsx_rearmed_analog_combo", "l3+r3")]
    } else {
        &[]
    }
}

/// Whether the Android touch UI offers a rewind history for this system.
pub fn android_rewinds(system_id: &str) -> bool {
    system_id == SNES.id
}

/// Whether the bundled Android core can back a rewind session.
pub fn android_core_rewinds(core_id: &str) -> bool {
    android_core_id(SNES.id) == Some(core_id)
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
pub fn android_core_shares_states(core_id: &str) -> bool {
    core_id == SNES.default_core_id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system_specs::system;

    #[test]
    fn android_rewind_is_snes_only() {
        for system in ANDROID_SYSTEMS {
            assert_eq!(
                android_core_shares_states(android_core_id(system.id).unwrap()),
                system.id == SNES.id
            );
            assert_eq!(android_rewinds(system.id), system.id == SNES.id);
            assert_eq!(
                android_core_rewinds(android_core_id(system.id).unwrap()),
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
        assert_eq!(android_core_id(GENESIS.id), Some("blastem"));
        for system in [SMS, GG, SG1000] {
            assert_eq!(android_core_id(system.id), Some("gearsystem"));
        }
        assert_eq!(android_core_id(NES.id), Some(NES.default_core_id));
        assert_eq!(android_core_id(crate::PSP.id), None);
        assert!(ANDROID_SYSTEMS
            .iter()
            .all(|system| android_core(system.id).is_some()));
    }

    #[test]
    fn blastem_preserves_genesis_button_positions() {
        let map = android_joypad_map(android_core_id(GENESIS.id).unwrap()).unwrap();
        assert_eq!([map[0], map[8], map[11]], [1, 0, 8]); // A, B, C
        assert_eq!([map[1], map[9], map[10]], [10, 9, 11]); // X, Y, Z
        assert_eq!(map[2..8], [2, 3, 4, 5, 6, 7]); // Mode, Start, D-pad
        assert_eq!(android_joypad_map(NES.default_core_id), None);
    }

    #[test]
    fn android_dualshock_is_specific_to_pcsx_rearmed() {
        let core = android_core_id(PSX.id).unwrap();
        assert_eq!(android_analog_pad_device(core), Some(517));
        assert_eq!(
            android_core_options(core),
            &[("pcsx_rearmed_analog_combo", "l3+r3")]
        );
        for core in [NES.default_core_id, BLASTEM] {
            assert_eq!(android_analog_pad_device(core), None);
            assert!(android_core_options(core).is_empty());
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
