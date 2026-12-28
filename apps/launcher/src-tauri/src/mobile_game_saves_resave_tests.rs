//! A checkpoint of our core that was interrupted blocks the cloud ("play and save
//! again") until a whole save is on disk, also when the player goes back to a core that
//! writes its save by itself.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cloud_sync::providers::fake_cloud_provider::FakeCloudProvider;
use cloud_sync::{SyncOptions, SyncScope, SyncUnit};
use system_catalog::{standard_core_for_system, LYNX, NES, NOSTYRA_LYNX, NOSTYRA_NES};

use super::tests::Phone;
use super::*;
use crate::cloud_game_result::SyncGameResult;
use crate::cloud_sync_jobs::{run_game_job, GameSyncRequest};
use crate::cloud_sync_state::JobKind;
use crate::cloud_test_harness::{fake_account, TestHost, SHA1_A};
use crate::mobile_account_saves::{adopt_local_save, checkpoint_dir};
use crate::mobile_save_checkpoint::recover;

const EEPROM_BOARD: u8 = 16;
const MMC1: u8 = 1;

/// A session of our core that dies while it writes `blocked`.
fn interrupted(phone: &Phone, core: &'static CoreSpec, size: usize, blocked: &str) {
    let mut session = phone.open(core, None);
    session.load_save(&mut vec![0; size]).unwrap();
    // A folder where the temporary file belongs makes the write fail.
    let temporary = phone.saves.join(format!("{blocked}.tmp"));
    fs::create_dir(&temporary).unwrap();
    assert!(session
        .flush(Some(vec![9; size]), None, CoreFiles::new())
        .is_err());
    fs::remove_dir(&temporary).unwrap();
    session.closed();
    assert!(phone.journal.join("pending").exists());
    assert!(recover(&phone.saves, &phone.journal).unwrap());
    assert!(needs_resave(&phone.journal));
}

/// A sync of the phone's folder with an empty cloud.
fn sync(phone: &mut Phone, system: &str) -> SyncGameResult {
    let host = TestHost::new("android");
    let journal = checkpoint_dir(host.root(), system, SHA1_A, "fake-0123456789abcdef");
    fs::create_dir_all(&journal).unwrap();
    if needs_resave(&phone.journal) {
        fs::write(journal.join("needs-resave"), b"1").unwrap();
    }
    let request = GameSyncRequest {
        game_id: 1,
        account: fake_account(&Arc::new(FakeCloudProvider::new())),
        scope: SyncScope {
            android: true,
            ..SyncScope::default()
        },
        units: vec![SyncUnit::game(system, SHA1_A, phone.saves.clone()).unwrap()],
        options: SyncOptions::both(),
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let stop = Arc::new(AtomicBool::new(false));
    run_game_job(&host, JobKind::Push, deadline, stop, &request)
}

#[test]
fn mobile_clean_old_core_session_clears_needs_resave() {
    let handy = standard_core_for_system(LYNX.id).unwrap();
    let mesen = standard_core_for_system(NES.id).unwrap();
    for (system, mapper, own, size, file, old) in [
        (LYNX.id, MMC1, &NOSTYRA_LYNX, 128, "content.eeprom", handy),
        (
            NES.id,
            EEPROM_BOARD,
            &NOSTYRA_NES,
            256,
            "content.eeprom256",
            mesen,
        ),
    ] {
        let mut phone = Phone::new(mapper);
        phone.put(file, &vec![1; size], 0);
        interrupted(&phone, own, size, file);
        assert_eq!(phone.read(file).unwrap(), vec![1; size], "{system}");
        assert_ne!(sync(&mut phone, system), SyncGameResult::Synced);
        let assigned = phone.root.path().join("assigned");
        assert!(adopt_local_save(&phone.saves, &assigned, &phone.journal).is_err());

        // A session that is killed never gets to `closed`.
        drop(phone.open(old, None));
        assert!(needs_resave(&phone.journal), "{system}");
        // The old core has no battery RAM to flush; it writes its file when it is unloaded.
        let mut session = phone.open(old, None);
        session.flush(None, None, CoreFiles::new()).unwrap();
        phone.put(file, &vec![2; size], 5);
        session.closed();
        assert!(!needs_resave(&phone.journal), "{system}");
        assert_eq!(sync(&mut phone, system), SyncGameResult::Synced);
        adopt_local_save(&phone.saves, &assigned, &phone.journal).unwrap();
    }
}

#[test]
fn mobile_needs_resave_stays_without_a_save_of_the_old_core() {
    let mesen = standard_core_for_system(NES.id).unwrap();
    // An ordinary cartridge: Mesen saves through the same battery RAM as our core.
    let phone = Phone::new(MMC1);
    phone.put(SRAM_FILE_NAME, &[1; 8192], 0);
    interrupted(&phone, &NOSTYRA_NES, 8192, SRAM_FILE_NAME);
    let mut session = phone.open(mesen, None);
    session.load_save(&mut [0; 8192]).unwrap();
    session
        .flush(Some(vec![1; 8192]), None, CoreFiles::new())
        .unwrap();
    session.closed();
    assert!(needs_resave(&phone.journal), "nothing was saved again");
    let mut session = phone.open(mesen, None);
    session.load_save(&mut [0; 8192]).unwrap();
    session
        .flush(Some(vec![2; 8192]), None, CoreFiles::new())
        .unwrap();
    assert!(!needs_resave(&phone.journal), "a new save");

    // Our own core never clears it by just closing, nor any core without the file.
    let phone = Phone::new(MMC1);
    phone.put("content.eeprom", &[1; 128], 0);
    interrupted(&phone, &NOSTYRA_LYNX, 128, "content.eeprom");
    phone.open(&NOSTYRA_LYNX, None).closed();
    assert!(needs_resave(&phone.journal));
    fs::remove_file(phone.saves.join("content.eeprom")).unwrap();
    phone
        .open(standard_core_for_system(LYNX.id).unwrap(), None)
        .closed();
    assert!(needs_resave(&phone.journal));
}
