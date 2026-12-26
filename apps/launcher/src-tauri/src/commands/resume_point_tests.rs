//! Resume point reading and warnings against scratch save folders.

use ipc_protocol::{CONTENT_EEPROM_FILE_NAME, SECOND_CARD_FILE_NAME, SRAM_FILE_NAME};
use system_catalog::{
    FLYCAST, HANDY, MESEN, NOSTYRA_DREAMCAST, NOSTYRA_LYNX, NOSTYRA_NES, NOSTYRA_PSX, PCSX_REARMED,
};

use super::*;

/// Lenient, untagged rule with the installed core `version`.
fn lenient(version: Option<&str>) -> StateLoadRule {
    StateLoadRule {
        installed_version: version.map(str::to_owned),
        ..StateLoadRule::default()
    }
}

fn scratch(name: &str) -> tempfile::TempDir {
    let prefix = format!("nostyra-resume-{name}-");
    tempfile::Builder::new().prefix(&prefix).tempdir().unwrap()
}

fn sidecar(sram: Option<u32>, patch: Option<u32>) -> StateSidecar {
    StateSidecar {
        core_name: "Snes9x".into(),
        core_version: "1.63".into(),
        created_at: 1_700_000_000,
        sram_crc32: sram,
        rom_patch_crc32: patch,
        ..StateSidecar::default()
    }
}

fn write_auto(dir: &Path, sidecar: &StateSidecar) {
    std::fs::write(dir.join("auto.state"), [0u8; 16]).unwrap();
    std::fs::write(dir.join("auto.json"), serde_json::to_vec(sidecar).unwrap()).unwrap();
}

#[test]
fn none_without_state_or_valid_sidecar() {
    let temp = scratch("none");
    let dir = temp.path();
    assert_eq!(read_resume_point(dir, None, &lenient(None)), None);
    std::fs::write(dir.join("auto.state"), b"x").unwrap();
    assert_eq!(
        read_resume_point(dir, None, &lenient(None)),
        None,
        "no sidecar"
    );
    std::fs::write(dir.join("auto.json"), b"{not json").unwrap();
    assert_eq!(
        read_resume_point(dir, None, &lenient(None)),
        None,
        "bad sidecar"
    );
    // Only slot files: no resume point.
    let other_temp = scratch("slots-only");
    let other = other_temp.path();
    std::fs::write(other.join("slot0.state"), b"x").unwrap();
    assert_eq!(read_resume_point(other, None, &lenient(None)), None);
}

#[test]
fn valid_point_without_warnings() {
    let temp = scratch("valid");
    let dir = temp.path();
    let sram = b"sram bytes";
    write_auto(dir, &sidecar(Some(crc32fast::hash(sram)), Some(7)));
    std::fs::write(dir.join(SRAM_FILE_NAME), sram).unwrap();
    std::fs::write(dir.join("auto.png"), b"png").unwrap();
    let point = read_resume_point(dir, Some(7), &lenient(Some("1.63"))).unwrap();
    assert_eq!(point.created_at, 1_700_000_000);
    assert_eq!(
        point.thumbnail_path,
        Some(dir.join("auto.png").to_string_lossy().into_owned())
    );
    assert!(point.warnings.is_empty(), "{:?}", point.warnings);
}

#[test]
fn newer_sram_warns_but_missing_srm_does_not() {
    let temp = scratch("sram");
    let dir = temp.path();
    write_auto(dir, &sidecar(Some(crc32fast::hash(b"old")), None));
    let point = read_resume_point(dir, None, &lenient(None)).unwrap();
    assert!(point.warnings.is_empty(), "no .srm yet");
    assert_eq!(point.thumbnail_path, None);
    std::fs::write(dir.join(SRAM_FILE_NAME), b"newer").unwrap();
    let point = read_resume_point(dir, None, &lenient(None)).unwrap();
    assert_eq!(point.warnings, [ResumeWarning::SramNewer]);
}

/// Whether Continue in `core` warns about a newer in-game save when the resume point
/// was taken with the battery RAM `then`.
fn warns_of_newer_save(core: &'static system_catalog::CoreSpec, dir: &Path, then: &[u8]) -> bool {
    let rule = StateLoadRule::for_core(core, None, None);
    let auto = |ext| state_file_for(dir, rule.state_stem_prefix, StateSlotId::Auto, ext);
    let saved = sidecar(Some(crc32fast::hash(then)), None);
    std::fs::write(auto(STATE_FILE_EXT), [0u8; 16]).unwrap();
    std::fs::write(auto(SIDECAR_FILE_EXT), serde_json::to_vec(&saved).unwrap()).unwrap();
    let point = read_resume_point(dir, None, &rule).unwrap();
    point.warnings.contains(&ResumeWarning::SramNewer)
}

#[test]
fn a_core_with_its_own_save_file_is_compared_with_that_file() {
    let temp = scratch("own-save-file");
    let dir = temp.path();
    std::fs::write(dir.join(SRAM_FILE_NAME), [9; 128]).unwrap(); // not this core's
    assert!(!warns_of_newer_save(&NOSTYRA_LYNX, dir, &[1; 128]));
    std::fs::write(dir.join(CONTENT_EEPROM_FILE_NAME), [1; 128]).unwrap();
    assert!(!warns_of_newer_save(&NOSTYRA_LYNX, dir, &[1; 128]), "equal");
    std::fs::write(dir.join(CONTENT_EEPROM_FILE_NAME), [2; 128]).unwrap();
    assert!(warns_of_newer_save(&NOSTYRA_LYNX, dir, &[1; 128]));
    // The other core of the system keeps its rule.
    assert!(!warns_of_newer_save(&HANDY, dir, &[9; 128]));
}

/// Continue on our PlayStation core brings back both cards as they were.
#[test]
fn a_newer_second_card_warns_like_the_first_one() {
    let temp = scratch("second-card");
    let dir = temp.path();
    let warns = |core, first: Option<u32>, second: Option<u32>| {
        let rule = StateLoadRule::for_core(core, None, None);
        let auto = |ext| state_file_for(dir, rule.state_stem_prefix, StateSlotId::Auto, ext);
        let saved = StateSidecar {
            core_name: core.id.into(),
            save_file_crc32: second,
            ..sidecar(first, None)
        };
        std::fs::write(auto(STATE_FILE_EXT), [0u8; 16]).unwrap();
        std::fs::write(auto(SIDECAR_FILE_EXT), serde_json::to_vec(&saved).unwrap()).unwrap();
        let warnings = read_resume_point(dir, None, &rule).unwrap().warnings;
        warnings == [ResumeWarning::SramNewer]
    };
    let [old, new] = [b"old", b"new"].map(|card| Some(crc32fast::hash(card)));
    std::fs::write(dir.join(SRAM_FILE_NAME), b"new").unwrap();
    assert!(!warns(&NOSTYRA_PSX, new, old), "no second card yet");
    std::fs::write(dir.join(SECOND_CARD_FILE_NAME), b"new").unwrap();
    assert!(!warns(&NOSTYRA_PSX, new, new));
    assert!(warns(&NOSTYRA_PSX, new, old), "second card");
    assert!(warns(&NOSTYRA_PSX, old, new), "first card");
    assert!(warns(&NOSTYRA_PSX, old, old), "both, one warning");
    // Resume points from before, and PCSX ReARMed, whose states leave the cards alone.
    assert!(!warns(&NOSTYRA_PSX, new, None));
    assert!(!warns(&PCSX_REARMED, new, old));
}

/// Continue on our Dreamcast core brings back the cards of all four controllers.
#[test]
fn a_newer_card_in_any_controller_warns() {
    let temp = scratch("card-files");
    let dir = temp.path();
    let warns = |core, cards: &[(&str, &[u8])]| {
        let rule = StateLoadRule::for_core(core, None, None);
        let auto = |ext| state_file_for(dir, rule.state_stem_prefix, StateSlotId::Auto, ext);
        let crcs = cards.iter();
        let saved = StateSidecar {
            core_name: core.id.into(),
            card_files_crc32: crcs
                .map(|(name, card)| ((*name).to_owned(), crc32fast::hash(card)))
                .collect(),
            ..sidecar(None, None)
        };
        std::fs::write(auto(STATE_FILE_EXT), [0u8; 16]).unwrap();
        std::fs::write(auto(SIDECAR_FILE_EXT), serde_json::to_vec(&saved).unwrap()).unwrap();
        let warnings = read_resume_point(dir, None, &rule).unwrap().warnings;
        warnings == [ResumeWarning::SramNewer]
    };
    let ours = &NOSTYRA_DREAMCAST;
    assert!(!warns(ours, &[("X.A1.bin", b"old")]), "no card yet");
    for name in ["X.A1.bin", "X.D1.bin", "other.bin"] {
        std::fs::write(dir.join(name), b"new").unwrap();
    }
    assert!(!warns(ours, &[]), "a resume point without cards");
    assert!(!warns(ours, &[("X.A1.bin", b"new"), ("X.D1.bin", b"new")]));
    assert!(warns(ours, &[("X.A1.bin", b"new"), ("X.D1.bin", b"old")]));
    assert!(warns(ours, &[("X.A1.bin", b"old"), ("X.D1.bin", b"new")]));
    assert!(!warns(ours, &[("other.bin", b"old")]), "not a card");
    assert!(
        !warns(&FLYCAST, &[("X.A1.bin", b"old")]),
        "its states leave the cards alone"
    );
}

#[test]
fn a_mirrored_save_is_compared_with_the_file_the_core_would_load() {
    let temp = scratch("mirrored-save");
    let dir = temp.path();
    let write = |name: &str, bytes: &[u8], time: u64| {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(time);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    };
    // Without a mirror: `save.srm`, whatever its size.
    write(SRAM_FILE_NAME, &[1; 8192], 1000);
    assert!(!warns_of_newer_save(&NOSTYRA_NES, dir, &[1; 8192]));
    assert!(warns_of_newer_save(&NOSTYRA_NES, dir, &[2; 8192]));
    // Another core's blank `save.srm` beside the real save.
    write(SRAM_FILE_NAME, &[0; 256], 2000);
    write("Game.eeprom256", &[3; 256], 1000);
    assert!(!warns_of_newer_save(&NOSTYRA_NES, dir, &[3; 256]));
    assert!(warns_of_newer_save(&NOSTYRA_NES, dir, &[1; 256]));
    // Progress from a phone, which writes only `save.srm`.
    write(SRAM_FILE_NAME, &[4; 256], 3000);
    assert!(warns_of_newer_save(&NOSTYRA_NES, dir, &[3; 256]));
    assert!(!warns_of_newer_save(&NOSTYRA_NES, dir, &[4; 256]));
    // The core without the mirror rule still compares `save.srm` alone.
    write("Game.eeprom256", &[5; 256], 4000);
    assert!(!warns_of_newer_save(&MESEN, dir, &[4; 256]));
}

#[test]
fn patch_and_core_version_changes() {
    let saved = sidecar(None, Some(1));
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), Some(1), &lenient(Some("1.63"))),
        []
    );
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), Some(2), &lenient(Some("1.63"))),
        [ResumeWarning::PatchChanged]
    );
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), None, &lenient(Some("1.64"))),
        [
            ResumeWarning::PatchChanged,
            ResumeWarning::CoreVersionChanged
        ]
    );
    // Unknown version on either side → no warning.
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), Some(1), &lenient(None)),
        []
    );
    let unknown = StateSidecar {
        core_version: String::new(),
        ..saved
    };
    assert_eq!(
        resume_warnings(
            &unknown,
            SaveCrcs::default(),
            Some(1),
            &lenient(Some("1.64"))
        ),
        []
    );
}

#[test]
fn m3_sidecar_without_new_fields_has_no_warnings() {
    let old = StateSidecar {
        sram_crc32: None,
        rom_patch_crc32: None,
        ..sidecar(None, None)
    };
    assert_eq!(
        resume_warnings(
            &old,
            SaveCrcs {
                sram: Some(5),
                save_file: Some(6),
                ..SaveCrcs::default()
            },
            None,
            &lenient(Some("1.63"))
        ),
        []
    );
    let json = serde_json::to_string(&ResumeWarning::CoreVersionChanged).unwrap();
    assert_eq!(json, "\"core-version-changed\"");
}

#[test]
fn patch_crc_follows_the_file_next_to_the_rom() {
    let temp = scratch("patch");
    let dir = temp.path();
    let rom = dir.join("Game.sfc");
    assert_eq!(current_patch_crc32(&rom), None);
    std::fs::write(dir.join("Game.ips"), b"PATCH").unwrap();
    assert_eq!(current_patch_crc32(&rom), Some(crc32fast::hash(b"PATCH")));
    // A second patch in the chain changes the CRC (chain = files concatenated).
    std::fs::write(dir.join("Game.ips1"), b"MORE").unwrap();
    assert_eq!(
        current_patch_crc32(&rom),
        Some(crc32fast::hash(b"PATCHMORE"))
    );
}

#[test]
fn strict_core_flags_another_version_as_incompatible_not_changed() {
    let saved = sidecar(None, None); // core version 1.63
    let strict = |version: &str| StateLoadRule {
        strict_version: true,
        core_display_name: "Dolphin",
        ..lenient(Some(version))
    };
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), None, &strict("1.64")),
        [ResumeWarning::StateIncompatible]
    );
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), None, &strict("1.63")),
        []
    );
    let json = serde_json::to_string(&ResumeWarning::StateIncompatible).unwrap();
    assert_eq!(json, "\"state-incompatible\"");
}

#[test]
fn another_cores_resume_point_is_incompatible_not_changed() {
    let saved = sidecar(None, None); // Snes9x 1.63
    let own = |core| StateLoadRule::for_core(core, Some("2".into()), None);
    assert_eq!(
        resume_warnings(
            &saved,
            SaveCrcs::default(),
            None,
            &own(&system_catalog::NOSTYRA_SNES)
        ),
        [ResumeWarning::StateIncompatible]
    );
    // The same version change on the core that made it is only a warning.
    let snes9x = system_catalog::core("snes9x").unwrap();
    assert_eq!(
        resume_warnings(&saved, SaveCrcs::default(), None, &own(snes9x)),
        [ResumeWarning::CoreVersionChanged]
    );
}

#[test]
fn other_disc_resume_point_is_incompatible_with_its_reason() {
    let temp = scratch("disc");
    let dir = temp.path();
    let disc2 = StateSidecar {
        content_tag: Some("GALE01:1:0".into()),
        ..sidecar(None, None)
    };
    write_auto(dir, &disc2);
    let disc1 = StateLoadRule {
        content_tag: Some("GALE01:0:0".into()),
        ..lenient(Some("1.63"))
    };
    let point = read_resume_point(dir, None, &disc1).unwrap();
    assert_eq!(point.warnings, [ResumeWarning::StateIncompatible]);
    assert_eq!(
        point.incompatible_reason.as_deref(),
        Some("Made from another disc or revision")
    );
    let same = read_resume_point(dir, None, &lenient(Some("1.63"))).unwrap();
    assert_eq!((same.warnings.len(), same.incompatible_reason), (0, None));
}
