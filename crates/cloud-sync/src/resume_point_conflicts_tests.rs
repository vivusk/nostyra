use std::time::{Duration, UNIX_EPOCH};

use ipc_protocol::StateSidecar;

use super::resume_stem;
use crate::conflict_choice::Choice;
use crate::providers::fake_cloud_provider::FakeCloudProvider;
use crate::sync_outcome::{SyncOptions, SyncStatus};
use crate::sync_scope::LateName;
use crate::sync_test_harness::Pc;
use crate::{SyncScope, SyncUnit};

const STATE: &str = "nostyra-auto.state";
const DETAILS: &str = "nostyra-auto.json";
/// A time far from the one the tests run at.
const T: u64 = 1_700_000_000;

fn phone() -> Pc {
    let mut phone = Pc::new("phone");
    phone.scope = SyncScope {
        android: true,
        own_core_states: true,
        ..SyncScope::default()
    };
    phone
}

/// The game is left at `at`, with `state` as its resume point.
fn leave_game(pc: &Pc, unit: &SyncUnit, state: &str, at: u64) {
    let details = StateSidecar {
        core_version: state.into(),
        created_at: at,
        ..StateSidecar::default()
    };
    pc.write(unit, STATE, state.as_bytes());
    pc.write(unit, DETAILS, &serde_json::to_vec(&details).unwrap());
    for file in [STATE, DETAILS] {
        let file = std::fs::File::options()
            .write(true)
            .open(pc.path(unit, file));
        let time = UNIX_EPOCH + Duration::from_secs(at);
        file.unwrap().set_modified(time).unwrap();
    }
}

/// The state, after a check that the details are its own.
fn resume_point(pc: &Pc, unit: &SyncUnit) -> String {
    let state = String::from_utf8(pc.read(unit, STATE).unwrap()).unwrap();
    let details: StateSidecar = serde_json::from_slice(&pc.read(unit, DETAILS).unwrap()).unwrap();
    assert_eq!(details.core_version, state);
    state
}

#[test]
fn the_newer_resume_point_wins_without_a_question() {
    for (on_desktop, on_phone, winner) in [(T + 9, T + 5, "desktop"), (T + 5, T + 9, "phone")] {
        let cloud = FakeCloudProvider::new();
        let (desktop, phone) = (Pc::new("desktop"), phone());
        let (there, here) = (desktop.game("G"), phone.game("G"));
        leave_game(&desktop, &there, "first", T);
        desktop.sync_ok(&cloud, &there);
        phone.sync_ok(&cloud, &here);
        assert_eq!(resume_point(&phone, &here), "first");

        leave_game(&desktop, &there, "desktop", on_desktop);
        leave_game(&phone, &here, "phone", on_phone);
        desktop.sync_ok(&cloud, &there);
        // Before play nothing is uploaded, and the player goes on from the winner already.
        let before_play = phone.sync(&cloud, &here, SyncOptions::pull_only());
        assert_eq!(before_play.unwrap().status, SyncStatus::Synced);
        assert_eq!(resume_point(&phone, &here), winner);
        phone.sync_ok(&cloud, &here);
        desktop.sync_ok(&cloud, &there);
        assert_eq!(resume_point(&phone, &here), winner);
        assert_eq!(resume_point(&desktop, &there), winner);
        assert!(!phone.backup_dirs(&here).is_empty(), "the other is kept");
    }
}

/// The first sync after the app learned to take resume points along: both devices have one,
/// and the phone's base lists the desktop's, which it never downloaded.
#[test]
fn an_updated_phone_does_not_ask_and_deletes_nothing() {
    for own in [None, Some(T + 5), Some(T - 5)] {
        let cloud = FakeCloudProvider::new();
        let (desktop, phone) = (Pc::new("desktop"), phone());
        let (there, here) = (desktop.game("G"), phone.game("G"));
        leave_game(&desktop, &there, "desktop", T);
        desktop.sync_ok(&cloud, &there);
        phone.sync_ok(&cloud, &here);
        let mut base = phone.base(&here).unwrap();
        assert!(base.late_names.remove(&LateName::OwnCoreResume));
        assert!(base.late_names.contains(&LateName::OwnCoreSlots));
        for file in [STATE, DETAILS] {
            phone.remove(&here, file);
            base.local.remove(file);
        }
        phone.bases.save(&here, &base).unwrap();
        if let Some(at) = own {
            leave_game(&phone, &here, "phone", at);
        }
        assert!(phone.sync_ok(&cloud, &here).deleted_remote.is_empty());
        desktop.sync_ok(&cloud, &there);
        let winner = if own > Some(T) { "phone" } else { "desktop" };
        assert_eq!(resume_point(&phone, &here), winner, "{own:?}");
        assert_eq!(resume_point(&desktop, &there), winner, "{own:?}");
    }
}

#[test]
fn with_the_in_game_save_in_conflict_one_answer_decides_for_both() {
    let cloud = FakeCloudProvider::new();
    let (desktop, phone) = (Pc::new("desktop"), phone());
    let (there, here) = (desktop.game("G"), phone.game("G"));
    for (pc, unit, name, at) in [
        (&desktop, &there, "desktop", T),
        (&phone, &here, "phone", T + 5),
    ] {
        leave_game(pc, unit, name, at);
        pc.write(unit, "save.srm", name.as_bytes());
    }
    desktop.sync_ok(&cloud, &there);
    let asked = phone.sync(&cloud, &here, SyncOptions::both()).unwrap();
    assert_eq!(asked.status, SyncStatus::NeedsChoice);
    assert_eq!(asked.conflicts.len(), 3);
    phone.sync_choosing(&cloud, &here, Choice::UseRemote);
    assert_eq!(resume_point(&phone, &here), "desktop");
    assert_eq!(phone.read(&here, "save.srm"), Some(b"desktop".to_vec()));
}

#[test]
fn slots_are_still_the_users_choice() {
    let cloud = FakeCloudProvider::new();
    let (desktop, phone) = (Pc::new("desktop"), phone());
    for pc in [&desktop, &phone] {
        let name = pc.device.device_name.clone();
        pc.write(&pc.game("G"), "nostyra-slot1.state", name.as_bytes());
    }
    desktop.sync_ok(&cloud, &desktop.game("G"));
    let asked = phone.sync(&cloud, &phone.game("G"), SyncOptions::both());
    assert_eq!(asked.unwrap().status, SyncStatus::NeedsChoice);
}

#[test]
fn files_of_a_resume_point() {
    for (path, stem) in [
        ("auto.state", Some("auto")),
        ("nostyra-auto.json", Some("nostyra-auto")),
        ("web-auto.state", Some("web-auto")),
        ("auto.png", None),
        ("slot1.state", None),
        ("save.srm", None),
        ("User/auto.state", None),
        ("nostyra-web-auto.state", None),
    ] {
        assert_eq!(resume_stem(path), stem, "{path}");
    }
}
