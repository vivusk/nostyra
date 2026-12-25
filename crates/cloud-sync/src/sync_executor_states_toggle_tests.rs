//! "Also sync save states" switched on one computer, through whole syncs: a state that was
//! never downloaded there is not "deleted", and no side loses one without being asked.

use crate::conflict_choice::Choice;
use crate::providers::local_folder_provider::LocalFolderProvider;
use crate::sync_outcome::{SyncOptions, SyncStatus};
use crate::sync_test_harness::{local_folder, Pc};
use crate::three_way_sync_planner::ConflictKind;
use crate::SyncUnit;

const STATE: &str = "slot1.state";

/// Rewrites the base as versions up to 0.7.x left it: without a word about the setting.
fn as_an_older_app_left_it(pc: &Pc, unit: &SyncUnit) {
    let mut base = pc.base(unit).unwrap();
    base.late_names.clear();
    assert!(base.live_sha(STATE).is_some());
    pc.bases.save(unit, &base).unwrap();
}

/// Two computers that both have the save and [`STATE`] of the game "G".
fn both_have_the_state(cloud: &LocalFolderProvider) -> (Pc, Pc) {
    let (a, b) = (Pc::new("A"), Pc::new("B"));
    a.write(&a.game("G"), "save.srm", b"srm");
    a.write(&a.game("G"), STATE, b"first");
    a.sync_ok(cloud, &a.game("G"));
    b.sync_ok(cloud, &b.game("G"));
    assert_eq!(b.read(&b.game("G"), STATE).as_deref(), Some(&b"first"[..]));
    (a, b)
}

#[test]
fn turning_states_on_does_not_delete_another_pcs_states() {
    for (older_app, first) in [
        (false, SyncOptions::both()),
        (false, SyncOptions::pull_only()),
        (true, SyncOptions::both()),
        (true, SyncOptions::pull_only()),
    ] {
        let (_dir, cloud) = local_folder();
        let (a, mut b) = (Pc::new("A"), Pc::new("B"));
        let (ua, ub) = (a.game("G"), b.game("G"));
        let states = [
            STATE,
            "auto.state",
            "web-slot1.state",
            "nostyra-slot1.state",
        ];
        a.write(&ua, "save.srm", b"srm");
        for state in states {
            a.write(&ua, state, b"state of A");
        }
        a.sync_ok(&cloud, &ua);
        b.scope.sync_states = false;
        b.sync_ok(&cloud, &ub);
        assert_eq!(b.read(&ub, STATE), None);
        if older_app {
            as_an_older_app_left_it(&b, &ub);
        }

        b.scope.sync_states = true;
        let on = b.sync(&cloud, &ub, first).unwrap();
        assert_eq!(on.status, SyncStatus::Synced);
        assert!(on.deleted_remote.is_empty(), "{on:?}");
        b.sync_ok(&cloud, &ub);
        assert!(a.sync_ok(&cloud, &ua).deleted_local.is_empty());
        for state in states {
            for (pc, unit) in [(&a, &ua), (&b, &ub)] {
                assert_eq!(
                    pc.read(unit, state).as_deref(),
                    Some(&b"state of A"[..]),
                    "{state}, older app {older_app}"
                );
            }
        }
    }
}

#[test]
fn off_and_on_again_keeps_states_made_elsewhere_meanwhile() {
    let (_dir, cloud) = local_folder();
    let (a, mut b) = (Pc::new("A"), Pc::new("B"));
    let (ua, ub) = (a.game("G"), b.game("G"));
    a.write(&ua, "save.srm", b"srm");
    a.sync_ok(&cloud, &ua);
    b.sync_ok(&cloud, &ub);
    b.scope.sync_states = false;
    a.write(&ua, "slot2.state", b"new on A");
    a.sync_ok(&cloud, &ua);
    b.sync_ok(&cloud, &ub);
    b.scope.sync_states = true;
    b.sync_ok(&cloud, &ub);
    a.sync_ok(&cloud, &ua);
    for (pc, unit) in [(&a, &ua), (&b, &ub)] {
        assert_eq!(
            pc.read(unit, "slot2.state").as_deref(),
            Some(&b"new on A"[..])
        );
    }
}

#[test]
fn a_real_deletion_with_the_setting_on_still_reaches_the_other_pc() {
    // (base of an older app, a pre-play pull between deleting and the full sync)
    for (older_app, pull_first) in [(false, false), (false, true), (true, false), (true, true)] {
        let (_dir, cloud) = local_folder();
        let (a, b) = both_have_the_state(&cloud);
        let (ua, ub) = (a.game("G"), b.game("G"));
        if older_app {
            as_an_older_app_left_it(&b, &ub);
        }
        b.remove(&ub, STATE);
        if pull_first {
            // Something new in the cloud, so that the pull writes a new base.
            a.write(&ua, "save.srm", b"srm 2");
            a.sync_ok(&cloud, &ua);
            let pulled = b.sync(&cloud, &ub, SyncOptions::pull_only()).unwrap();
            assert_eq!(pulled.pulled, ["save.srm"]);
        }
        assert_eq!(b.sync_ok(&cloud, &ub).deleted_remote, [STATE]);
        assert_eq!(a.sync_ok(&cloud, &ua).deleted_local, [STATE]);
        assert_eq!(a.read(&ua, STATE), None);
        assert_eq!(a.backup_of(&ua, "local", STATE).unwrap(), b"first");
    }
}

#[test]
fn a_state_downloaded_after_turning_the_setting_on_can_be_deleted_everywhere() {
    let (_dir, cloud) = local_folder();
    let (a, mut b) = both_have_the_state(&cloud);
    let (ua, ub) = (a.game("G"), b.game("G"));
    b.scope.sync_states = false;
    a.write(&ua, "save.srm", b"srm 2");
    a.sync_ok(&cloud, &ua);
    b.sync_ok(&cloud, &ub);
    b.scope.sync_states = true;
    let on = b.sync_ok(&cloud, &ub);
    assert!(on.pulled.is_empty() && on.pushed.is_empty(), "{on:?}");
    b.remove(&ub, STATE);
    assert_eq!(b.sync_ok(&cloud, &ub).deleted_remote, [STATE]);
    assert_eq!(a.sync_ok(&cloud, &ua).deleted_local, [STATE]);
}

#[test]
fn a_state_changed_while_the_setting_was_off_is_not_lost() {
    for older_app in [false, true] {
        for a_changed_too in [false, true] {
            for choice in [Choice::KeepLocal, Choice::UseRemote] {
                let (_dir, cloud) = local_folder();
                let (a, mut b) = both_have_the_state(&cloud);
                let (ua, ub) = (a.game("G"), b.game("G"));
                b.scope.sync_states = false;
                b.write(&ub, STATE, b"played on B, setting off");
                a.write(&ua, "save.srm", b"srm 2");
                let mut in_cloud = &b"first"[..];
                if a_changed_too {
                    in_cloud = b"played on A";
                    a.write(&ua, STATE, in_cloud);
                }
                a.sync_ok(&cloud, &ua);
                b.sync_ok(&cloud, &ub);
                if older_app {
                    as_an_older_app_left_it(&b, &ub);
                }

                b.scope.sync_states = true;
                let asked = b.sync(&cloud, &ub, SyncOptions::both()).unwrap();
                assert_eq!(asked.status, SyncStatus::NeedsChoice);
                assert_eq!(asked.conflicts.len(), 1);
                assert_eq!(asked.conflicts[0].path, STATE);
                assert_eq!(asked.conflicts[0].kind, ConflictKind::BothChanged);
                let mine = b"played on B, setting off";
                assert_eq!(b.read(&ub, STATE).as_deref(), Some(&mine[..]));

                b.sync_choosing(&cloud, &ub, choice);
                a.sync_ok(&cloud, &ua);
                let (kept, side, lost) = match choice {
                    Choice::KeepLocal => (&mine[..], "cloud", in_cloud),
                    Choice::UseRemote => (in_cloud, "local", &mine[..]),
                };
                assert_eq!(a.read(&ua, STATE).as_deref(), Some(kept));
                assert_eq!(b.read(&ub, STATE).as_deref(), Some(kept));
                assert_eq!(b.backup_of(&ub, side, STATE).as_deref(), Some(lost));
            }
        }
    }
}

#[test]
fn a_state_made_while_the_setting_was_off_is_uploaded() {
    let (_dir, cloud) = local_folder();
    let (a, mut b) = both_have_the_state(&cloud);
    let (ua, ub) = (a.game("G"), b.game("G"));
    b.scope.sync_states = false;
    b.write(&ub, "slot3.state", b"new on B");
    b.write(&ub, "save.srm", b"srm of B");
    assert_eq!(b.sync_ok(&cloud, &ub).pushed, ["save.srm"]);
    b.scope.sync_states = true;
    assert_eq!(b.sync_ok(&cloud, &ub).pushed, ["slot3.state"]);
    assert_eq!(a.sync_ok(&cloud, &ua).pulled, ["save.srm", "slot3.state"]);
}

#[test]
fn a_first_download_that_could_not_be_placed_is_no_deletion() {
    let (_dir, cloud) = local_folder();
    let (a, mut b) = (Pc::new("A"), Pc::new("B"));
    let (ua, ub) = (a.game("G"), b.game("G"));
    a.write(&ua, "save.srm", b"srm");
    a.write(&ua, STATE, b"state of A");
    a.sync_ok(&cloud, &ua);
    b.scope.sync_states = false;
    b.sync_ok(&cloud, &ub);
    b.scope.sync_states = true;
    // A folder of that name: the downloaded file cannot be moved into place.
    let blocked = b.path(&ub, STATE);
    std::fs::create_dir(&blocked).unwrap();
    for _ in 0..2 {
        let outcome = b.sync(&cloud, &ub, SyncOptions::both()).unwrap();
        assert_eq!(outcome.skipped_busy, [STATE]);
        assert!(outcome.deleted_remote.is_empty());
    }
    std::fs::remove_dir(&blocked).unwrap();
    assert_eq!(b.sync_ok(&cloud, &ub).pulled, [STATE]);
}
