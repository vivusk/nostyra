//! Files that joined the phone's scope later (`LateName`), through whole syncs: a phone
//! never deletes in the cloud what it has not downloaded, and an ordinary change made
//! offline is pushed without a question.

use crate::base_manifest_store::BaseManifest;
use crate::conflict_choice::Choice;
use crate::providers::fake_cloud_provider::FakeCloudProvider;
use crate::sync_outcome::{SyncOptions, SyncStatus, SyncUnitError};
use crate::sync_test_harness::Pc;
use crate::{SyncScope, SyncUnit};

const OWN_SLOT: &str = "nostyra-slot1.state";
const OWN_CLOCK: &str = "rtc.nostyra.bin";

fn phone(sync_states: bool) -> Pc {
    let mut phone = Pc::new("phone");
    phone.scope = SyncScope {
        android: true,
        sync_states,
        own_core_states: true,
        ..SyncScope::default()
    };
    phone
}

/// A desktop's `files` in the cloud, not yet on any phone.
fn uploaded(cloud: &FakeCloudProvider, files: &[&str]) -> Pc {
    let desktop = Pc::new("desktop");
    for file in files {
        desktop.write(&desktop.game("G"), file, file.as_bytes());
    }
    desktop.sync_ok(cloud, &desktop.game("G"));
    desktop
}

/// Rewrites the phone's base as the app version without `late_names` left it: every cloud
/// file listed, `never_downloaded` neither here nor in the stats.
fn as_an_older_app_left_it(phone: &Pc, unit: &SyncUnit, never_downloaded: &[&str]) {
    let mut base: BaseManifest = phone.base(unit).unwrap();
    base.late_names.clear();
    for path in never_downloaded {
        phone.remove(unit, path);
        base.local.remove(*path);
        assert!(base.live_sha(path).is_some());
    }
    phone.bases.save(unit, &base).unwrap();
}

#[test]
fn a_change_made_offline_is_pushed_after_a_pre_play_pull() {
    for sync_states in [false, true] {
        let cloud = FakeCloudProvider::new();
        let mut files = vec![OWN_SLOT, OWN_CLOCK, "save.srm"];
        if sync_states {
            files.push("slot1.state");
        }
        let desktop = uploaded(&cloud, &files);
        let phone = phone(sync_states);
        let unit = phone.game("G");
        phone.sync_ok(&cloud, &unit);
        for file in &files {
            phone.write(&unit, file, format!("{file} played offline").as_bytes());
        }
        let before_play = phone.sync(&cloud, &unit, SyncOptions::pull_only()).unwrap();
        assert_eq!(before_play.status, SyncStatus::Synced);
        assert!(before_play.pulled.is_empty() && before_play.pushed.is_empty());
        assert!(phone.base(&unit).unwrap().local.is_empty(), "no stats left");

        let after = phone.sync_ok(&cloud, &unit);
        assert_eq!(after.pushed, files);
        desktop.sync_ok(&cloud, &desktop.game("G"));
        for file in &files {
            let expected = format!("{file} played offline").into_bytes();
            assert_eq!(desktop.read(&desktop.game("G"), file), Some(expected));
        }
    }
}

#[test]
fn a_file_deleted_after_its_download_stays_deleted() {
    let cloud = FakeCloudProvider::new();
    let desktop = uploaded(&cloud, &["save.srm", OWN_SLOT, OWN_CLOCK]);
    let phone = phone(false);
    let unit = phone.game("G");
    phone.sync_ok(&cloud, &unit);
    phone.remove(&unit, OWN_SLOT);
    let before_play = phone.sync(&cloud, &unit, SyncOptions::pull_only()).unwrap();
    assert!(before_play.pulled.is_empty(), "{before_play:?}");
    let after = phone.sync_ok(&cloud, &unit);
    assert_eq!(after.deleted_remote, [OWN_SLOT]);
    assert!(phone.sync_ok(&cloud, &unit).pulled.is_empty());
    let there = desktop.sync_ok(&cloud, &desktop.game("G"));
    assert_eq!(there.deleted_local, [OWN_SLOT]);
}

#[test]
fn an_updated_phone_downloads_what_was_out_of_its_scope() {
    for first in [SyncOptions::pull_only(), SyncOptions::both()] {
        let cloud = FakeCloudProvider::new();
        let desktop = uploaded(&cloud, &["save.srm", OWN_SLOT, OWN_CLOCK]);
        let phone = phone(false);
        let unit = phone.game("G");
        phone.sync_ok(&cloud, &unit);
        as_an_older_app_left_it(&phone, &unit, &[OWN_SLOT, OWN_CLOCK]);
        let outcome = phone.sync(&cloud, &unit, first).unwrap();
        // Before play the clock comes first: it belongs to the in-game save.
        let mut pulled = outcome.pulled;
        pulled.sort();
        assert_eq!(pulled, [OWN_SLOT, OWN_CLOCK]);
        assert!(outcome.deleted_remote.is_empty());
        let there = desktop.sync_ok(&cloud, &desktop.game("G"));
        assert!(there.deleted_local.is_empty() && there.pulled.is_empty());
    }
}

#[test]
fn a_first_download_that_could_not_be_placed_is_repeated() {
    let cloud = FakeCloudProvider::new();
    uploaded(&cloud, &["save.srm", OWN_SLOT, OWN_CLOCK]);
    let phone = phone(false);
    let unit = phone.game("G");
    phone.sync_ok(&cloud, &unit);
    as_an_older_app_left_it(&phone, &unit, &[OWN_SLOT, OWN_CLOCK]);
    // A folder of that name: the downloaded file cannot be moved into place.
    let blocked = phone.path(&unit, OWN_SLOT);
    std::fs::create_dir(&blocked).unwrap();
    let first = phone.sync(&cloud, &unit, SyncOptions::both()).unwrap();
    assert_eq!(first.skipped_busy, [OWN_SLOT]);
    assert!(first.deleted_remote.is_empty());
    // Still blocked: nothing may be deleted in the cloud meanwhile.
    let second = phone.sync(&cloud, &unit, SyncOptions::both()).unwrap();
    assert_eq!(second.skipped_busy, [OWN_SLOT]);
    assert!(second.deleted_remote.is_empty());

    std::fs::remove_dir(&blocked).unwrap();
    let third = phone.sync_ok(&cloud, &unit);
    assert_eq!(third.pulled, [OWN_SLOT]);
    assert!(third.deleted_remote.is_empty());
}

/// A system whose states no other device can load: only its memory cards sync.
#[test]
fn slots_out_of_scope_stay_in_the_cloud_beside_the_cards() {
    const CARDS: [&str; 2] = ["T1401N.A1.bin", "T1401N.B1.bin"];
    let cloud = FakeCloudProvider::new();
    let desktop = uploaded(&cloud, &[CARDS[0], CARDS[1], OWN_SLOT, "slot1.state"]);
    let mut phone = phone(false);
    phone.scope.own_core_states = false;
    let unit = phone.game("G");
    assert_eq!(phone.sync_ok(&cloud, &unit).pulled, CARDS);
    // Its own slot of that name is another one, and stays there.
    phone.write(&unit, OWN_SLOT, b"made on the phone");
    phone.write(&unit, CARDS[1], b"played on the phone");
    let after = phone.sync_ok(&cloud, &unit);
    assert_eq!(after.pushed, [CARDS[1]]);
    assert!(after.pulled.is_empty() && after.deleted_remote.is_empty());
    let there = desktop.sync_ok(&cloud, &desktop.game("G"));
    assert_eq!(there.pulled, [CARDS[1]]);
    assert!(there.deleted_local.is_empty());
    let slot = desktop.read(&desktop.game("G"), OWN_SLOT);
    assert_eq!(slot, Some(OWN_SLOT.into()));
}

/// A phone whose app did not know the cards has them listed, but never downloaded.
#[test]
fn an_updated_phone_downloads_the_cards_and_deletes_none() {
    let cloud = FakeCloudProvider::new();
    uploaded(&cloud, &["save.srm", "T1401N.A1.bin"]);
    let phone = phone(false);
    let unit = phone.game("G");
    phone.sync_ok(&cloud, &unit);
    as_an_older_app_left_it(&phone, &unit, &["T1401N.A1.bin"]);
    let outcome = phone.sync_ok(&cloud, &unit);
    assert_eq!(outcome.pulled, ["T1401N.A1.bin"]);
    assert!(outcome.deleted_remote.is_empty());
}

/// PSP on a phone: whole saves go both ways. The rest of a desktop's stick and the states
/// stay in the cloud, and a phone that has not downloaded a save does not delete it.
#[test]
fn the_saves_of_a_memory_stick_sync_whole() {
    const DATA: &str = "PSP/SAVEDATA/ULUS1/DATA.BIN";
    const ICON: &str = "PSP/SAVEDATA/ULUS1/ICON0.PNG";
    const SFO: &str = "PSP/SAVEDATA/ULUS1/PARAM.SFO";
    const OWN: &str = "PSP/GAME/NOSTYRA/saves/1.dat";
    const ADD_ON: &str = "PSP/GAME/ULUS1/ADDON.EDAT";
    const DRAFT: &str = "PSP/SAVEDATA/ULUS1/DATA.BIN.nostyra.tmp";
    const COPY: &str = "PSP%2FSAVEDATA%2FULUS1%2FDATA.BIN.before-import-nostyra_psp";
    let cloud = FakeCloudProvider::new();
    let desktop = uploaded(&cloud, &[DATA, ICON, OWN, ADD_ON, OWN_SLOT]);
    let on_desktop = desktop.game("G");
    let mut phone = phone(false);
    phone.scope.own_core_states = false;
    let unit = phone.game("G");
    // Saved on the phone before the first sync: another save, nothing to decide.
    phone.write(&unit, "PSP/SAVEDATA/ULUS2/A", b"phone");
    let first = phone.sync_ok(&cloud, &unit);
    assert_eq!(first.pulled, [OWN, DATA, ICON]);
    assert_eq!(first.pushed, ["PSP/SAVEDATA/ULUS2/A"]);
    assert!(first.deleted_remote.is_empty());

    for (path, bytes) in [
        (DATA, &b"new"[..]),
        (SFO, b"new sfo"),
        (DRAFT, b"n"),
        (COPY, b""),
    ] {
        phone.write(&unit, path, bytes);
    }
    phone.write(&unit, OWN_SLOT, b"of the phone");
    phone.remove(&unit, ICON);
    let played = phone.sync_ok(&cloud, &unit);
    assert_eq!(played.pushed, [DATA, SFO]);
    assert_eq!(played.deleted_remote, [ICON]);
    let there = desktop.sync_ok(&cloud, &on_desktop);
    assert_eq!(there.pulled, [DATA, SFO, "PSP/SAVEDATA/ULUS2/A"]);
    assert_eq!(there.deleted_local, [ICON]);
    for path in [ADD_ON, OWN_SLOT, OWN] {
        assert_eq!(desktop.read(&on_desktop, path), Some(path.into()), "{path}");
    }

    // Both have changed the same save: one question about all of it.
    phone.write(&unit, DATA, b"phone");
    desktop.write(&on_desktop, SFO, b"desktop");
    desktop.sync_ok(&cloud, &on_desktop);
    let asked = phone.sync(&cloud, &unit, SyncOptions::both()).unwrap();
    assert_eq!(asked.status, SyncStatus::NeedsChoice);
    let paths: Vec<&str> = asked.conflicts.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, [DATA, SFO]);
    phone.sync_choosing(&cloud, &unit, Choice::UseRemote);
    assert_eq!(phone.read(&unit, DATA), Some(b"new".to_vec()));
    assert_eq!(phone.read(&unit, SFO), Some(b"desktop".to_vec()));

    // The core has not finished a save: nothing goes out until it has.
    phone.write(&unit, "complete.nostyra.tmp", b"");
    let stopped = phone.sync(&cloud, &unit, SyncOptions::both());
    assert!(matches!(stopped, Err(SyncUnitError::InterruptedSave)));
}
