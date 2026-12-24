//! Core choice files against a scratch data folder.
#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use super::*;

fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("nostyra-core-choice-")
        .tempdir()
        .unwrap()
}

fn write_raw(root: &Path, system: &str, bytes: &[u8]) -> PathBuf {
    let path = core_choice_path(root, system);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn nothing_chosen_reads_none_and_creates_nothing() {
    let temp = scratch();
    assert_eq!(read_core_choice(temp.path(), "snes"), None);
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn a_choice_is_read_back_per_system_and_the_default_is_written_too() {
    let temp = scratch();
    let root = temp.path();
    write_core_choice(root, "snes", "nostyra_snes").unwrap();
    assert_eq!(
        read_core_choice(root, "snes").as_deref(),
        Some("nostyra_snes")
    );
    assert_eq!(read_core_choice(root, "nes"), None);
    let file = root.join("config").join("core-choices").join("snes.json");
    assert_eq!(std::fs::read(&file).unwrap(), br#"{"core":"nostyra_snes"}"#);
    // Back to the default core: its id is stored, the file stays.
    write_core_choice(root, "snes", "snes9x").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), br#"{"core":"snes9x"}"#);
}

#[test]
fn damaged_files_read_none_and_stay_as_they_are() {
    let temp = scratch();
    let root = temp.path();
    let too_long = format!(r#"{{"core":"{}"}}"#, "a".repeat(MAX_ID_CHARS + 1));
    let huge = format!(
        r#"{{"core":"snes9x","x":"{}"}}"#,
        "a".repeat(MAX_FILE_BYTES as usize)
    );
    for raw in [
        "",
        "{not json",
        r#"{"other":"snes9x"}"#,
        r#"{"core":7}"#,
        r#"{"core":""}"#,
        r#"{"core":"../evil"}"#,
        r#"{"core":"Snes9x"}"#,
        r#"{"core":"sn\u0000es"}"#,
        &too_long,
        &huge,
    ] {
        let path = write_raw(root, "snes", raw.as_bytes());
        assert_eq!(read_core_choice(root, "snes"), None, "{raw:.40}");
        assert_eq!(std::fs::read(path).unwrap(), raw.as_bytes(), "{raw:.40}");
    }
}

#[test]
fn unknown_fields_and_unknown_cores_are_kept_readable() {
    let temp = scratch();
    let raw = br#"{"core":"from_a-newer_version2","at":5}"#;
    write_raw(temp.path(), "snes", raw);
    assert_eq!(
        read_core_choice(temp.path(), "snes").as_deref(),
        Some("from_a-newer_version2")
    );
}

#[test]
fn ids_that_are_no_plain_names_are_refused() {
    let temp = scratch();
    let root = temp.path();
    for (system, core) in [("../snes", "snes9x"), ("", "snes9x"), ("snes", "a/b")] {
        let err = write_core_choice(root, system, core).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{system} {core}");
    }
    assert_eq!(read_core_choice(root, "../snes"), None);
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}
