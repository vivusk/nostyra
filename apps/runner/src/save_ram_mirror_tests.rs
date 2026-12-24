//! Loading and writing a battery RAM that is kept in two files, on scratch save folders.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use system_catalog::{CoreSpec, MESEN, NES, NOSTYRA_NES};

use super::*;
use crate::runner_real_core_suite::scratch;

const SIZE: usize = 256;
const SAVE: &str = "save.srm";
const MIRROR: &str = "Game.eeprom256";

fn paths(core: &'static CoreSpec, data: &Path) -> RunnerDataPaths {
    let game = (&NES, core);
    RunnerDataPaths::resolve(Some(data), Path::new("Game.nes"), game, Some("ab12")).unwrap()
}

fn put(paths: &RunnerDataPaths, name: &str, bytes: &[u8], seconds: u64) {
    let path = paths.saves_dir.join(name);
    fs::write(&path, bytes).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// Name, contents and time of every file in the save folder.
fn files(paths: &RunnerDataPaths) -> Vec<(String, Vec<u8>, SystemTime)> {
    let mut files: Vec<_> = fs::read_dir(&paths.saves_dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let modified = entry.metadata().unwrap().modified().unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, fs::read(entry.path()).unwrap(), modified)
        })
        .collect();
    files.sort();
    files
}

fn names(paths: &RunnerDataPaths) -> Vec<String> {
    files(paths).into_iter().map(|(name, ..)| name).collect()
}

fn read(paths: &RunnerDataPaths, name: &str) -> Vec<u8> {
    fs::read(paths.saves_dir.join(name)).unwrap()
}

#[test]
fn only_the_cores_and_sizes_of_the_registry_have_a_mirror() {
    let data = scratch("mirror-rule");
    let own = paths(&NOSTYRA_NES, data.path());
    assert!(MirroredSave::load(&own, &mut [0; 8192]).is_none());
    assert!(MirroredSave::load(&own, &mut []).is_none());
    assert!(MirroredSave::load(&own, &mut [0; 128]).is_some());
    let mesen = paths(&MESEN, data.path());
    assert!(MirroredSave::load(&mesen, &mut [0; SIZE]).is_none());
}

/// Other boards have battery RAM of these sizes, too (Namco 163, Taito X1-005): every
/// core keeps it in `save.srm`.
#[test]
fn only_cartridges_with_an_eeprom_have_a_mirror() {
    let data = scratch("mirror-boards");
    let rom = data.path().join("Game.nes");
    let header = |mapper: u8| {
        let mut header = *b"NES\x1A\x01\x01\x02\0\0\0\0\0\0\0\0\0";
        header[6] |= mapper << 4;
        header[7] = mapper & 0xF0;
        header
    };
    let mirrored = |paths: &RunnerDataPaths| MirroredSave::load(paths, &mut [0; 128]).is_some();
    for (mapper, expected) in [
        (16, true),
        (159, true),
        (19, false),
        (80, false),
        (207, false),
    ] {
        fs::write(&rom, header(mapper)).unwrap();
        let game = (&NES, &NOSTYRA_NES);
        let paths = RunnerDataPaths::resolve(Some(data.path()), &rom, game, Some("ab12")).unwrap();
        assert_eq!(mirrored(&paths), expected, "mapper {mapper}");
        // A soft patch can move the game to another board.
        let patched = paths.with_content(&rom, Some(&header(16)));
        assert!(mirrored(&patched), "mapper {mapper} patched to 16");
        let patched = patched.with_content(&rom, Some(&header(4)));
        assert!(!mirrored(&patched), "mapper {mapper} patched to 4");
    }
}

#[test]
fn a_new_game_gets_both_files_at_its_first_write() {
    let data = scratch("mirror-new");
    let paths = paths(&NOSTYRA_NES, data.path()).with_content(Path::new("in/content.nes"), None);
    let mut region = [0xFF; SIZE];
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    assert_eq!(region, [0xFF; SIZE], "the core's own blank memory");
    assert!(!save.is_out_of_step(), "nothing to write yet");
    save.write(&[1; SIZE]).unwrap();
    assert_eq!(names(&paths), ["content.eeprom256", SAVE]);
    assert_eq!(read(&paths, SAVE), [1; SIZE]);
    assert_eq!(read(&paths, "content.eeprom256"), [1; SIZE]);
}

/// Desktop writes both files, the phone goes on with `save.srm` alone, the desktop
/// takes the phone's progress and keeps the older mirror.
#[test]
fn progress_from_a_phone_wins_over_the_older_mirror() {
    let data = scratch("mirror-phone");
    let paths = paths(&NOSTYRA_NES, data.path());
    let mut region = [0; SIZE];
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    save.write(&[1; SIZE]).unwrap();
    let later = SystemTime::now() + Duration::from_secs(60);
    put(
        &paths,
        SAVE,
        &[2; SIZE],
        later.duration_since(UNIX_EPOCH).unwrap().as_secs(),
    );

    let before = files(&paths);
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    assert_eq!(region, [2; SIZE]);
    assert_eq!(files(&paths), before, "loading writes nothing");
    assert!(save.is_out_of_step(), "written even without new progress");
    save.write(&region).unwrap();
    assert!(!save.is_out_of_step());
    let older = format!("{MIRROR}.before-import-older");
    assert_eq!(names(&paths), [MIRROR, &older, SAVE]);
    assert_eq!(read(&paths, MIRROR), [2; SIZE]);
    assert_eq!(read(&paths, &older), [1; SIZE]);

    // The copy is of the save that lost, not of later progress.
    save.write(&[3; SIZE]).unwrap();
    assert_eq!(read(&paths, &older), [1; SIZE]);
    assert_eq!(read(&paths, MIRROR), read(&paths, SAVE));
}

#[test]
fn the_other_cores_newer_progress_wins_over_the_save_file() {
    let data = scratch("mirror-newer");
    let paths = paths(&NOSTYRA_NES, data.path());
    put(&paths, SAVE, &[1; SIZE], 1000);
    put(&paths, MIRROR, &[2; SIZE], 2000);
    let mut region = [0; SIZE];
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    assert_eq!(region, [2; SIZE]);
    save.write(&region).unwrap();
    assert_eq!(read(&paths, SAVE), [2; SIZE]);
    let older = format!("{SAVE}.before-import-older");
    assert_eq!(read(&paths, &older), [1; SIZE]);
}

/// A mirror under the ROM's former name stays in step, and the other core finds the
/// progress under today's name as well.
#[test]
fn a_renamed_rom_gets_a_mirror_under_its_new_name() {
    let data = scratch("mirror-renamed");
    let paths = paths(&NOSTYRA_NES, data.path());
    put(&paths, "Old.eeprom256", &[5; SIZE], 1000);
    put(&paths, SAVE, &[5; SIZE], 1000);
    let mut region = [0; SIZE];
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    assert!(save.is_out_of_step());
    save.write(&region).unwrap();
    assert_eq!(names(&paths), [MIRROR, "Old.eeprom256", SAVE]);
    assert_eq!(read(&paths, MIRROR), [5; SIZE]);
}

/// Progress whose copy fails is not overwritten; the other file is, and the next write
/// makes up for it.
#[test]
fn a_superseded_save_that_cannot_be_copied_is_not_overwritten() {
    let data = scratch("mirror-copy-fails");
    let paths = paths(&NOSTYRA_NES, data.path());
    put(&paths, MIRROR, &[1; SIZE], 1000);
    put(&paths, SAVE, &[2; SIZE], 2000);
    let blocked = paths
        .saves_dir
        .join(format!("{MIRROR}.before-import-older"));
    fs::create_dir(&blocked).unwrap(); // a file cannot replace a folder
    let mut region = [0; SIZE];
    let mut save = MirroredSave::load(&paths, &mut region).unwrap();
    assert!(save.write(&[3; SIZE]).is_err());
    assert!(save.is_out_of_step(), "tried again at the next flush");
    assert_eq!(read(&paths, SAVE), [3; SIZE]);
    assert_eq!(read(&paths, MIRROR), [1; SIZE], "kept");
    fs::remove_dir(&blocked).unwrap();
    save.write(&[3; SIZE]).unwrap();
    assert!(!save.is_out_of_step());
    assert_eq!(read(&paths, MIRROR), [3; SIZE]);
    assert_eq!(fs::read(&blocked).unwrap(), [1; SIZE]);
}
