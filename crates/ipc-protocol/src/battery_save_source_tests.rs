//! Which of `save.srm` and its mirrors wins, on real files with set times.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal
use std::fs::File;
use std::time::Duration;

use super::*;
use crate::SRAM_FILE_NAME;

const SIZE: usize = 256;
const MIRROR: &str = "Game.eeprom256";

/// Writes `name` as saved `minute` minutes after a fixed time.
fn write(dir: &Path, name: &str, bytes: &[u8], minute: u64) {
    fs::write(dir.join(name), bytes).unwrap();
    File::options()
        .write(true)
        .open(dir.join(name))
        .unwrap()
        .set_modified(time(minute))
        .unwrap();
}

fn time(minute: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 60 * minute)
}

/// (file, first byte of it and of all others, minutes); `size` bytes.
type SaveFile = (&'static str, u8, usize, u64);

fn source(files: &[SaveFile]) -> (Option<(String, u8)>, Vec<String>, bool) {
    let temp = tempfile::tempdir().unwrap();
    for &(name, byte, size, minute) in files {
        write(temp.path(), name, &vec![byte; size], minute);
    }
    let found = battery_save_source(temp.path(), SRAM_FILE_NAME, "eeprom", SIZE).unwrap();
    let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    let launcher = battery_save_file(temp.path(), SRAM_FILE_NAME, "eeprom", &[SIZE, 128]);
    if found.mirrors.is_empty() {
        assert_eq!(launcher, Some(temp.path().join(SRAM_FILE_NAME)));
    } else {
        assert_eq!(launcher.as_ref(), found.save.as_ref().map(|(path, _)| path));
    }
    (
        found.save.map(|(path, bytes)| (name(&path), bytes[0])),
        found.superseded.iter().map(name).collect(),
        found.out_of_step,
    )
}

/// Label, files, expected save (name, fill byte), superseded names, out of step.
type Case = (
    &'static str,
    &'static [SaveFile],
    Option<(&'static str, u8)>,
    &'static [&'static str],
    bool,
);

#[test]
fn the_newest_usable_file_wins_and_other_progress_is_superseded() {
    const SRM: &str = SRAM_FILE_NAME;
    let table: &[Case] = &[
        ("no file", &[], None, &[], false),
        (
            "only save.srm: the mirror is missing",
            &[(SRM, 1, 256, 5)],
            Some((SRM, 1)),
            &[],
            true,
        ),
        (
            "only the mirror",
            &[(MIRROR, 2, 256, 5)],
            Some((MIRROR, 2)),
            &[],
            true,
        ),
        (
            "older mirror (a phone went on)",
            &[(SRM, 1, 256, 9), (MIRROR, 2, 256, 5)],
            Some((SRM, 1)),
            &[MIRROR],
            true,
        ),
        (
            "newer mirror (the other core went on)",
            &[(SRM, 1, 256, 5), (MIRROR, 2, 256, 9)],
            Some((MIRROR, 2)),
            &[SRM],
            true,
        ),
        (
            "same time",
            &[(SRM, 1, 256, 5), (MIRROR, 2, 256, 5)],
            Some((SRM, 1)),
            &[MIRROR],
            true,
        ),
        (
            "same contents",
            &[(SRM, 3, 256, 5), (MIRROR, 3, 256, 9)],
            Some((MIRROR, 3)),
            &[],
            false,
        ),
        (
            "newer zeros of the right size",
            &[(SRM, 0, 256, 9), (MIRROR, 2, 256, 5)],
            Some((MIRROR, 2)),
            &[],
            true,
        ),
        (
            "newer zeros as Mesen writes them",
            &[(SRM, 0, 8192, 9), (MIRROR, 2, 256, 5)],
            Some((MIRROR, 2)),
            &[],
            true,
        ),
        (
            "newer erased mirror",
            &[(SRM, 1, 256, 5), (MIRROR, 0xFF, 256, 9)],
            Some((SRM, 1)),
            &[],
            true,
        ),
        (
            "newer save.srm of another size",
            &[(SRM, 1, 8192, 9), (MIRROR, 2, 256, 5)],
            Some((MIRROR, 2)),
            &[SRM],
            true,
        ),
        (
            "nothing usable, but something to keep",
            &[(SRM, 1, 100, 9), (MIRROR, 0, 256, 5)],
            None,
            &[SRM],
            false,
        ),
        (
            "two mirrors",
            &[
                (SRM, 1, 256, 5),
                (MIRROR, 2, 256, 7),
                ("Old name.eeprom256", 3, 256, 6),
            ],
            Some((MIRROR, 2)),
            &[SRM, "Old name.eeprom256"],
            true,
        ),
        (
            "other names",
            &[
                ("Game.eeprom128", 1, 256, 5),
                ("._Game.eeprom256", 2, 256, 6),
                ("Game.eeprom256.before-import-older", 3, 256, 7),
                ("eeprom256", 4, 256, 8),
            ],
            None,
            &[],
            false,
        ),
    ];
    for &(what, files, save, superseded, out_of_step) in table {
        // The launcher looks at both sizes; the last case has a mirror of the other one.
        if what == "other names" {
            let temp = tempfile::tempdir().unwrap();
            for &(name, byte, size, minute) in files {
                write(temp.path(), name, &vec![byte; size], minute);
            }
            let found = battery_save_source(temp.path(), SRM, "eeprom", SIZE).unwrap();
            assert_eq!(found, BatterySaveSource::default(), "{what}");
            continue;
        }
        let expected = (
            save.map(|(name, byte)| (name.to_owned(), byte)),
            superseded.iter().map(|&name| name.to_owned()).collect(),
            out_of_step,
        );
        assert_eq!(source(files), expected, "{what}");
    }
}

#[test]
fn the_launcher_takes_the_size_from_the_mirrors_name() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = || battery_save_file(dir, SRAM_FILE_NAME, "eeprom", &[256, 128]);
    write(dir, SRAM_FILE_NAME, &[1; 8192], 5);
    assert_eq!(file(), Some(dir.join(SRAM_FILE_NAME)), "an ordinary game");
    write(dir, "Game.eeprom128", &[2; 128], 1);
    assert_eq!(
        file(),
        Some(dir.join("Game.eeprom128")),
        "save.srm has another size"
    );
    write(dir, SRAM_FILE_NAME, &[1; 128], 5);
    assert_eq!(file(), Some(dir.join(SRAM_FILE_NAME)));
    write(dir, SRAM_FILE_NAME, &[0; 128], 5);
    write(dir, "Game.eeprom128", &[0; 128], 1);
    assert_eq!(file(), None, "no save yet");
    let missing = dir.join("no-such-folder");
    let found = battery_save_source(&missing, SRAM_FILE_NAME, "eeprom", 256).unwrap();
    assert_eq!(found, BatterySaveSource::default());
}

#[test]
fn a_superseded_save_is_kept_with_its_time_and_replaces_the_one_before() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let kept = dir.join("save.srm.before-import-older");
    for (byte, minute) in [(1, 5), (2, 6)] {
        write(dir, SRAM_FILE_NAME, &[byte; 4], minute);
        keep_superseded(&dir.join(SRAM_FILE_NAME)).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), [byte; 4]);
        assert_eq!(
            fs::metadata(&kept).unwrap().modified().unwrap(),
            time(minute)
        );
    }
    assert!(keep_superseded(&dir.join("missing")).is_err());
    assert_eq!(
        fs::read_dir(dir).unwrap().count(),
        2,
        "no temporary file left"
    );
}

#[test]
fn a_core_uses_the_file_it_has_read_or_will_create() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("pcsx-card2.mcd");
    assert!(core_uses_save_file(&file, &[0; 4]), "no file yet");
    fs::write(&file, [1; 4]).unwrap();
    assert!(core_uses_save_file(&file, &[1; 4]));
    assert!(!core_uses_save_file(&file, &[0; 4]), "damaged");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(!core_uses_save_file(&file, &[0; 4]), "cannot be read");
}
