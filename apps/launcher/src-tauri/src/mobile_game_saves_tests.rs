//! Loading, copying and writing the save files of a session, on real folders.

use std::time::{Duration, SystemTime};

use super::*;
use crate::cloud_unit_guard::mobile_save_dir;
use system_catalog::{standard_core_for_system, LYNX, NOSTYRA_LYNX, NOSTYRA_NES, NOSTYRA_SNES};

/// Mapper of the Bandai boards with an EEPROM, and an ordinary one.
const EEPROM_BOARD: u8 = 16;
const MMC1: u8 = 1;
const MIRROR: &str = "content.eeprom256";

pub(super) struct Phone {
    pub(super) root: tempfile::TempDir,
    pub(super) saves: PathBuf,
    pub(super) journal: PathBuf,
    rom: PathBuf,
}

impl Phone {
    pub(super) fn new(mapper: u8) -> Self {
        let root = tempfile::tempdir().unwrap();
        let rom = root.path().join("content.rom");
        let mut header = b"NES\x1a\x01\x01".to_vec();
        header.extend([mapper << 4, mapper & 0xF0, 0, 0, 0, 0, 0, 0, 0, 0]);
        fs::write(&rom, header).unwrap();
        let saves = root.path().join("saves");
        fs::create_dir(&saves).unwrap();
        let journal = root.path().join("journal");
        Self {
            root,
            saves,
            journal,
            rom,
        }
    }

    pub(super) fn open(&self, core: &'static CoreSpec, account: Option<&str>) -> GameSaves {
        GameSaves::prepare(&self.saves, &self.journal, Some(core), &self.rom, account)
    }

    pub(super) fn read(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.saves.join(name)).ok()
    }

    /// Writes `name` as saved `minute` minutes after a fixed time.
    pub(super) fn put(&self, name: &str, bytes: &[u8], minute: u64) {
        let path = self.saves.join(name);
        fs::write(&path, bytes).unwrap();
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 60 * minute);
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    pub(super) fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.saves).unwrap();
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn default_core(system: &str) -> &'static CoreSpec {
    standard_core_for_system(system).unwrap()
}

#[test]
fn mobile_lynx_save_round_trip() {
    let mut phone = Phone::new(MMC1);
    phone.saves = mobile_save_dir(phone.saves, LYNX.id, "owner-a");
    fs::create_dir_all(&phone.saves).unwrap();
    phone.put("content.eeprom", &[1; 128], 0);
    let mut eeprom = [0; 128];
    let mut session = phone.open(&NOSTYRA_LYNX, Some("owner-a"));
    session.load_save(&mut eeprom).unwrap();
    assert_eq!(eeprom, [1; 128]);
    session
        .flush(Some(eeprom.to_vec()), None, CoreFiles::new())
        .unwrap();
    assert!(!phone.journal.exists(), "nothing changed, nothing written");
    eeprom[5] = 9;
    session
        .flush(Some(eeprom.to_vec()), None, CoreFiles::new())
        .unwrap();
    session.closed();

    let mut again = [0; 128];
    let mut session = phone.open(&NOSTYRA_LYNX, Some("owner-a"));
    session.load_save(&mut again).unwrap();
    assert_eq!(again, eeprom);
    assert_eq!(phone.read(SRAM_FILE_NAME), None);
    // The folder is the account's own: its copies need no account name.
    let copy = "content.eeprom.before-import-nostyra_lynx";
    assert_eq!(phone.names(), ["content.eeprom", copy]);
    assert_eq!(phone.read(copy).unwrap(), [1; 128]);
}

#[test]
fn mobile_clock_goes_to_the_file_of_the_core() {
    let phone = Phone::new(MMC1);
    phone.put("rtc.bin", &[7; 20], 0);
    let mut session = phone.open(&NOSTYRA_SNES, None);
    let mut clock = [0; 20];
    session.load_clock(&mut clock).unwrap();
    assert_eq!(clock, [0; 20], "the standard core's clock is not read");
    session
        .flush(None, Some(vec![3; 20]), CoreFiles::new())
        .unwrap();
    assert_eq!(phone.read("rtc.nostyra.bin").unwrap(), [3; 20]);
    assert_eq!(phone.read("rtc.bin").unwrap(), [7; 20]);

    let mut session = phone.open(default_core("snes"), None);
    session.load_clock(&mut clock).unwrap();
    assert_eq!(clock, [7; 20]);
    session
        .flush(Some(vec![1; 8]), Some(clock.to_vec()), CoreFiles::new())
        .unwrap();
    assert_eq!(phone.read(SRAM_FILE_NAME).unwrap(), [1; 8]);
}

#[test]
fn mobile_blank_oversize_srm_starts_empty() {
    // Mesen leaves 8 KiB of zeros for a game whose EEPROM it keeps in the mirror.
    let phone = Phone::new(EEPROM_BOARD);
    phone.put(SRAM_FILE_NAME, &[0; 8192], 0);
    let mut session = phone.open(&NOSTYRA_NES, None);
    let mut eeprom = [0xAA; 256];
    session.load_save(&mut eeprom).unwrap();
    assert_eq!(eeprom, [0xAA; 256], "the core's own initial contents");
    session
        .flush(Some(eeprom.to_vec()), None, CoreFiles::new())
        .unwrap();
    assert_eq!(
        phone.read(SRAM_FILE_NAME).unwrap().len(),
        8192,
        "not touched"
    );
    session
        .flush(Some(vec![5; 256]), None, CoreFiles::new())
        .unwrap();
    for name in [SRAM_FILE_NAME, MIRROR] {
        assert_eq!(phone.read(name).unwrap(), [5; 256], "{name}");
    }

    // An ordinary cartridge: a save longer than its memory still stops the game.
    let phone = Phone::new(MMC1);
    let mut save = vec![0; 8192];
    save[8000] = 1;
    phone.put(SRAM_FILE_NAME, &save, 0);
    for core in [&NOSTYRA_NES, default_core("nes")] {
        let mut session = phone.open(core, None);
        let error = session.load_save(&mut [0; 256]).unwrap_err();
        assert!(error.contains("larger than core memory"), "{error}");
        assert_eq!(phone.read(SRAM_FILE_NAME).unwrap(), save);
    }
}

#[test]
fn mobile_newer_mirror_is_loaded_and_the_older_save_kept() {
    for (srm_minute, winner) in [(1, 2), (9, 1)] {
        let phone = Phone::new(EEPROM_BOARD);
        phone.put(SRAM_FILE_NAME, &[1; 256], srm_minute);
        phone.put(MIRROR, &[2; 256], 5);
        let mut session = phone.open(&NOSTYRA_NES, None);
        let mut eeprom = [0; 256];
        session.load_save(&mut eeprom).unwrap();
        assert_eq!(eeprom, [winner; 256]);
        // Unchanged, but the files differ: both must hold the save the player sees.
        session
            .flush(Some(eeprom.to_vec()), None, CoreFiles::new())
            .unwrap();
        assert_eq!(phone.read(SRAM_FILE_NAME).unwrap(), eeprom);
        assert_eq!(phone.read(MIRROR).unwrap(), eeprom);
        let loser = if winner == 2 { SRAM_FILE_NAME } else { MIRROR };
        let kept = phone.read(&format!("{loser}.before-import-older"));
        assert_eq!(kept.unwrap(), [3 - winner; 256]);
        let files = phone.names();
        session
            .flush(Some(eeprom.to_vec()), None, CoreFiles::new())
            .unwrap();
        assert_eq!(phone.names(), files, "in step now");
    }
}

#[cfg(unix)] // Windows has no such file name
#[test]
fn mobile_mirror_with_an_odd_name_does_not_stop_saving() {
    let phone = Phone::new(EEPROM_BOARD);
    let odd = "Game: The Game.eeprom256";
    phone.put(odd, &[2; 256], 5);
    let mut session = phone.open(&NOSTYRA_NES, None);
    let mut eeprom = [0; 256];
    session.load_save(&mut eeprom).unwrap();
    assert_eq!(eeprom, [2; 256], "still read");
    session
        .flush(Some(vec![3; 256]), None, CoreFiles::new())
        .unwrap();
    assert_eq!(phone.read(SRAM_FILE_NAME).unwrap(), [3; 256]);
    assert_eq!(phone.read(MIRROR).unwrap(), [3; 256]);
    assert_eq!(phone.read(odd).unwrap(), [2; 256]);
}

#[test]
fn mobile_save_that_cannot_be_copied_is_not_overwritten() {
    let phone = Phone::new(EEPROM_BOARD);
    phone.put(SRAM_FILE_NAME, &[1; 256], 9);
    phone.put(MIRROR, &[2; 256], 5);
    // A folder in the place of the copy.
    let blocked = phone.saves.join(format!("{MIRROR}.before-import-older"));
    fs::create_dir_all(blocked.join("x")).unwrap();
    let mut session = phone.open(&NOSTYRA_NES, None);
    session.load_save(&mut [0; 256]).unwrap();
    assert!(session
        .flush(Some(vec![3; 256]), None, CoreFiles::new())
        .is_err());
    assert_eq!(
        phone.read(SRAM_FILE_NAME).unwrap(),
        [3; 256],
        "progress is safe"
    );
    assert_eq!(phone.read(MIRROR).unwrap(), [2; 256]);
    fs::remove_dir_all(&blocked).unwrap();
    session
        .flush(Some(vec![3; 256]), None, CoreFiles::new())
        .unwrap();
    assert_eq!(phone.read(MIRROR).unwrap(), [3; 256]);
    assert_eq!(fs::read(&blocked).unwrap(), [2; 256]);
}

#[test]
fn mobile_backup_before_first_own_core_session() {
    let phone = Phone::new(MMC1);
    phone.put(SRAM_FILE_NAME, b"by snes9x", 0);
    drop(phone.open(default_core("snes"), None));
    assert_eq!(
        phone.names(),
        [SRAM_FILE_NAME],
        "nothing for the standard core"
    );
    let copy = "save.srm.before-import-nostyra_snes";
    let mut session = phone.open(&NOSTYRA_SNES, None);
    assert_eq!(
        phone.read(copy).unwrap(),
        b"by snes9x",
        "before any loading"
    );
    session.load_save(&mut [0; 9]).unwrap();
    session
        .flush(Some(b"by ours..".to_vec()), None, CoreFiles::new())
        .unwrap();
    drop(phone.open(&NOSTYRA_SNES, None));
    assert_eq!(phone.read(copy).unwrap(), b"by snes9x", "never replaced");
    // Back to the standard core: its first session after ours has a copy, too.
    drop(phone.open(default_core("snes"), None));
    let back = "save.srm.before-import-snes9x";
    assert_eq!(phone.read(back).unwrap(), b"by ours..");

    // No save yet: only the empty marker, which is enough for the way back.
    let phone = Phone::new(MMC1);
    let mut session = phone.open(&NOSTYRA_SNES, None);
    assert_eq!(phone.names(), ["no-save.before-import-nostyra_snes"]);
    session.load_save(&mut [0; 4]).unwrap();
    session
        .flush(Some(b"ours".to_vec()), None, CoreFiles::new())
        .unwrap();
    drop(phone.open(default_core("snes"), None));
    assert_eq!(phone.read(back).unwrap(), b"ours");
}

#[test]
fn mobile_backup_is_kept_per_account() {
    let phone = Phone::new(MMC1);
    let copy = |account: &str| format!("save.srm.before-import-nostyra_snes-{account}");
    for account in ["owner-a", "owner-b"] {
        // The switch puts this account's save into the shared folder.
        phone.put(SRAM_FILE_NAME, account.as_bytes(), 0);
        drop(phone.open(&NOSTYRA_SNES, Some(account)));
    }
    for account in ["owner-a", "owner-b"] {
        assert_eq!(phone.read(&copy(account)).unwrap(), account.as_bytes());
    }
    phone.put(SRAM_FILE_NAME, b"owner-c", 0);
    let files = phone.names();
    drop(phone.open(default_core("snes"), Some("owner-c")));
    assert_eq!(phone.names(), files, "C never used another core");
}

#[test]
fn mobile_backup_when_the_old_core_returns_after_the_first_sign_in() {
    let phone = Phone::new(MMC1);
    let mut session = phone.open(&NOSTYRA_SNES, None);
    session.load_save(&mut [0; 4]).unwrap();
    session
        .flush(Some(b"ours".to_vec()), None, CoreFiles::new())
        .unwrap();
    drop(phone.open(default_core("snes"), Some("owner-a")));
    let copy = "save.srm.before-import-snes9x-owner-a";
    assert_eq!(phone.read(copy).unwrap(), b"ours");
}

#[test]
fn mobile_library_outside_the_registry_uses_the_common_files() {
    let phone = Phone::new(MMC1);
    phone.put(SRAM_FILE_NAME, b"old", 0);
    let mut session = GameSaves::prepare(&phone.saves, &phone.journal, None, &phone.rom, None);
    let mut region = [0; 3];
    session.load_save(&mut region).unwrap();
    assert_eq!(&region, b"old");
    session
        .flush(
            Some(b"new".to_vec()),
            Some(b"clock".to_vec()),
            CoreFiles::new(),
        )
        .unwrap();
    assert_eq!(phone.names(), ["rtc.bin", SRAM_FILE_NAME]);
}
