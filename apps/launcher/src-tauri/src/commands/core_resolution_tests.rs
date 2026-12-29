//! Choice → core table against scratch data folders and stub libraries.

use super::*;
use system_catalog::{NOSTYRA_GBA, NOSTYRA_SNES};

pub(crate) fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("nostyra-core-resolve-")
        .tempdir()
        .unwrap()
}

/// Puts a stub library of `spec` into `dir`.
pub(crate) fn add_library(dir: &Path, spec: &CoreSpec) -> PathBuf {
    let name = format!("{}.{}", spec.library_stem, std::env::consts::DLL_EXTENSION);
    let path = dir.join(name);
    std::fs::write(&path, b"stub").unwrap();
    path
}

#[test]
fn missing_core_names_the_core_and_system() {
    let (cores, data) = (scratch(), scratch());
    // Chosen, because our cores may lie beside the test exe (`cargo test --workspace`).
    config_layers::write_core_choice(data.path(), "snes", "snes9x").unwrap();
    config_layers::write_core_choice(data.path(), "nes", "mesen").unwrap();
    // Only snes9x installed: NES games need their own core.
    let snes9x = core_manager::current_platform_core_source("snes9x").unwrap();
    std::fs::write(cores.path().join(snes9x.library_file_name), b"stub").unwrap();
    let resolve = |system| installed_core_for_platform(data.path(), cores.path(), system);
    let (resolution, path) = resolve("snes").unwrap();
    assert_eq!(resolution.core.id, "snes9x");
    assert!(path.is_file());
    let err = resolve("nes").unwrap_err();
    assert_eq!(err.kind, "core_missing");
    assert_eq!(err.core_id, Some("mesen"));
    assert!(err.message.contains("NES"), "{}", err.message);
    assert_eq!(resolve("no-such-system").unwrap_err().kind, "invalid");
    assert_eq!(core_by_id("../evil").unwrap_err().kind, "invalid");
}

#[test]
fn the_stored_choice_decides_and_is_never_rewritten() {
    use CoreFallbackReason::{FileMissing, NotForSystem, Unknown};
    let (with_core, without) = (scratch(), scratch());
    add_library(with_core.path(), &NOSTYRA_SNES);
    add_library(with_core.path(), &NOSTYRA_GBA);
    // (stored id, core file present, core that plays, fallback name + reason)
    let table = [
        (None, true, "nostyra_snes", None),
        (None, false, "snes9x", None),
        (Some("snes9x"), true, "snes9x", None),
        (Some("snes9x"), false, "snes9x", None),
        (Some("nostyra_snes"), true, "nostyra_snes", None),
        (
            Some("nostyra_snes"),
            false,
            "snes9x",
            Some((Some("Nostyra SNES"), FileMissing)),
        ),
        (
            Some("nostyra_snes9"),
            true,
            "nostyra_snes",
            Some((None, Unknown)),
        ),
        (
            Some("nostyra_gba"),
            true,
            "nostyra_snes",
            Some((Some("Nostyra GBA"), NotForSystem)),
        ),
        (
            Some("mesen"),
            true,
            "nostyra_snes",
            Some((Some("Mesen"), NotForSystem)),
        ),
    ];
    for (stored, present, plays, fallback) in table {
        let data = scratch();
        let file = data.path().join("config/core-choices/snes.json");
        if let Some(id) = stored {
            config_layers::write_core_choice(data.path(), "snes", id).unwrap();
        }
        let before = std::fs::read(&file).ok();
        let dirs = [if present { &with_core } else { &without }
            .path()
            .to_path_buf()];
        let resolution = chosen_core_in(data.path(), &dirs, "snes").unwrap();
        assert_eq!(resolution.core.id, plays, "{stored:?} {present}");
        let expected = fallback.map(|(wanted_name, reason)| CoreFallback {
            wanted_id: stored.unwrap().into(),
            wanted_name,
            reason,
        });
        assert_eq!(resolution.fallback, expected, "{stored:?} {present}");
        assert_eq!(std::fs::read(&file).ok(), before, "{stored:?}: only read");
    }
}

#[test]
fn a_choice_counts_for_its_own_system_only() {
    let data = scratch();
    let dirs = [data.path().to_path_buf()];
    add_library(data.path(), &system_catalog::NOSTYRA_GB);
    config_layers::write_core_choice(data.path(), "gb", "mgba").unwrap();
    let core = |system| chosen_core_in(data.path(), &dirs, system).unwrap().core.id;
    assert_eq!(core("gb"), "mgba");
    assert_eq!(core("gbc"), "nostyra_gb");
}

#[test]
fn fallback_label_is_the_name_or_the_stored_id() {
    let mut fallback = CoreFallback {
        wanted_id: "nostyra_snes".into(),
        wanted_name: Some("Nostyra SNES"),
        reason: CoreFallbackReason::FileMissing,
    };
    assert_eq!(fallback.wanted_label(), "Nostyra SNES");
    assert_eq!(
        serde_json::to_value(&fallback).unwrap(),
        serde_json::json!({
            "wantedId": "nostyra_snes",
            "wantedName": "Nostyra SNES",
            "reason": "file-missing",
        })
    );
    fallback.wanted_name = None;
    assert_eq!(fallback.wanted_label(), "nostyra_snes");
}

#[test]
fn bundled_cores_have_the_app_version_and_downloaded_ones_their_record() {
    let temp = scratch();
    let conn = storage_db::open_database(&temp.path().join("nostyra.db")).unwrap();
    let snes9x = core_by_id("snes9x").unwrap();
    assert_eq!(
        core_version(&conn, &NOSTYRA_SNES).unwrap().as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(core_version(&conn, snes9x).unwrap(), None);
    let record = storage_db::InstalledCoreRecord {
        id: snes9x.id.into(),
        platform_id: "snes".into(),
        library_path: "snes9x".into(),
        version: Some("1.63".into()),
        sha256: String::new(),
        installed_at: 1,
    };
    storage_db::save_installed_core(&conn, &record).unwrap();
    assert_eq!(
        core_version(&conn, snes9x).unwrap().as_deref(),
        Some("1.63")
    );
}
