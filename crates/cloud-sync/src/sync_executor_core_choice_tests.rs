//! The core choices unit over whole syncs of simulated devices: changes of different systems
//! are merged, of the same system the last one wins without a question.

use crate::base_manifest_store::{account_key, BaseManifestStore};
use crate::cloud_index::{read_index, INDEX_PATH};
use crate::providers::fake_cloud_provider::FakeCloudProvider;
use crate::sync_manifest::RemoteManifest;
use crate::sync_test_harness::Pc;

/// Long before the tests run: every download is "newer" than all choices made at these times.
const T1: u64 = 1_700_000_100;
const T2: u64 = 1_700_000_200;
const T3: u64 = 1_700_000_300;

fn devices() -> (FakeCloudProvider, Pc, Pc) {
    let (a, b) = (Pc::for_core_choices("A"), Pc::for_core_choices("B"));
    (FakeCloudProvider::new(), a, b)
}

/// Two rounds: everything one device sent has reached the other.
fn settle(cloud: &FakeCloudProvider, order: [&Pc; 2]) {
    for pc in order.into_iter().chain(order) {
        pc.sync_core_choices(cloud);
    }
}

fn manifest(cloud: &FakeCloudProvider) -> RemoteManifest {
    let bytes = cloud.get("shared/core-choices/manifest.json").unwrap();
    RemoteManifest::parse(&bytes).unwrap()
}

fn sign_in(pc: &mut Pc, account: &str) {
    pc.bases = BaseManifestStore::new(pc.root(), &account_key("local_folder", account));
}

fn lose_base(pc: &Pc) {
    std::fs::remove_file(pc.bases.path_for(&pc.core_choices())).unwrap();
}

#[test]
fn a_choice_reaches_the_other_device_byte_for_byte() {
    let (cloud, a, b) = devices();
    a.choose_core("snes", "nostyra_snes", T1);
    assert_eq!(a.sync_core_choices(&cloud).pushed, ["snes.json"]);
    assert_eq!(b.sync_core_choices(&cloud).pulled, ["snes.json"]);
    let bytes = a.read(&a.core_choices(), "snes.json");
    assert!(bytes.is_some());
    assert_eq!(b.read(&b.core_choices(), "snes.json"), bytes);
    // Going back to the default core is a change like any other.
    b.choose_core("snes", "snes9x", T2);
    settle(&cloud, [&b, &a]);
    assert_eq!(a.chosen_core("snes").as_deref(), Some("snes9x"));
}

#[test]
fn changes_of_different_systems_are_both_kept() {
    let (cloud, a, b) = devices();
    a.choose_core("snes", "snes9x", T1);
    a.choose_core("gba", "mgba", T1);
    settle(&cloud, [&a, &b]);
    a.choose_core("snes", "nostyra_snes", T2);
    b.choose_core("gba", "nostyra_gba", T3);
    settle(&cloud, [&a, &b]);
    for pc in [&a, &b] {
        assert_eq!(pc.chosen_core("snes").as_deref(), Some("nostyra_snes"));
        assert_eq!(pc.chosen_core("gba").as_deref(), Some("nostyra_gba"));
    }
}

#[test]
fn the_last_change_of_the_same_system_wins_whoever_syncs_first() {
    for synced_before in [false, true] {
        for a_first in [true, false] {
            let (cloud, a, b) = devices();
            if synced_before {
                a.choose_core("snes", "first", T1);
                settle(&cloud, [&a, &b]);
            }
            a.choose_core("snes", "older", T2);
            b.choose_core("snes", "newer", T3);
            let lost = a.read(&a.core_choices(), "snes.json");
            settle(&cloud, if a_first { [&a, &b] } else { [&b, &a] });
            for pc in [&a, &b] {
                assert_eq!(pc.chosen_core("snes").as_deref(), Some("newer"));
            }
            // The losing file is kept on the device that replaced it.
            assert_eq!(a.backup_of(&a.core_choices(), "local", "snes.json"), lost);
            if a_first {
                assert_eq!(b.backup_of(&b.core_choices(), "cloud", "snes.json"), lost);
            }
        }
    }
}

#[test]
fn going_back_to_the_old_core_is_a_later_change_too() {
    // (A went back after B's change made offline?, what stays)
    for (back_at, stays) in [(T3 + 1, "snes9x"), (T3 - 1, "nostyra_snes")] {
        let (cloud, a, b) = devices();
        a.choose_core("snes", "snes9x", T1);
        settle(&cloud, [&a, &b]);
        a.choose_core("snes", "nostyra_snes", T2);
        a.sync_core_choices(&cloud);
        a.choose_core("snes", "snes9x", back_at);
        a.sync_core_choices(&cloud);
        b.choose_core("snes", "nostyra_snes", T3);
        settle(&cloud, [&b, &a]);
        for pc in [&a, &b] {
            assert_eq!(pc.chosen_core("snes").as_deref(), Some(stays));
        }
    }
}

#[test]
fn going_back_here_before_a_sync_is_a_later_change_too() {
    // (B went back after A's change?, what stays)
    for (back_at, stays) in [(T3, "snes9x"), (T2 - 1, "nostyra_snes")] {
        let (cloud, a, b) = devices();
        a.choose_core("snes", "snes9x", T1);
        settle(&cloud, [&a, &b]);
        a.choose_core("snes", "nostyra_snes", T2);
        let lost = a.read(&a.core_choices(), "snes.json");
        a.sync_core_choices(&cloud);
        // B, offline meanwhile, tried a third core: its file has the content of the base.
        b.choose_core("snes", "third", back_at - 1);
        b.choose_core("snes", "snes9x", back_at);
        settle(&cloud, [&b, &a]);
        for pc in [&a, &b] {
            assert_eq!(pc.chosen_core("snes").as_deref(), Some(stays));
        }
        if stays == "snes9x" {
            assert_eq!(manifest(&cloud).files["snes.json"].modified_at, T3);
            assert_eq!(b.backup_of(&b.core_choices(), "cloud", "snes.json"), lost);
        }
        let generation = manifest(&cloud).generation;
        settle(&cloud, [&a, &b]);
        assert_eq!(manifest(&cloud).generation, generation, "settled");
    }
}

#[test]
fn a_downloaded_choice_does_not_follow_into_an_account_with_its_own() {
    let (one, two) = (FakeCloudProvider::new(), FakeCloudProvider::new());
    let (a, mut b, c) = (
        Pc::for_core_choices("A"),
        Pc::for_core_choices("B"),
        Pc::for_core_choices("C"),
    );
    c.choose_core("snes", "older", T1);
    c.sync_core_choices(&one);
    a.choose_core("snes", "newer", T2);
    sign_in(&mut b, "two");
    settle(&two, [&a, &b]);
    // B visits account one and comes back: the base of account two is still there.
    sign_in(&mut b, "one");
    assert_eq!(b.sync_core_choices(&one).pulled, ["snes.json"]);
    assert_eq!(b.chosen_core("snes").as_deref(), Some("older"));
    sign_in(&mut b, "two");
    assert_eq!(b.sync_core_choices(&two).pulled, ["snes.json"]);
    settle(&two, [&a, &b]);
    for pc in [&a, &b] {
        assert_eq!(pc.chosen_core("snes").as_deref(), Some("newer"));
    }
    assert_eq!(manifest(&two).generation, 1, "B sent nothing");

    // A choice made on B during the visit is a real change and does follow.
    sign_in(&mut b, "one");
    b.sync_core_choices(&one);
    b.choose_core("snes", "third", T3);
    b.sync_core_choices(&one);
    sign_in(&mut b, "two");
    assert_eq!(b.sync_core_choices(&two).pushed, ["snes.json"]);
    settle(&two, [&a, &b]);
    assert_eq!(a.chosen_core("snes").as_deref(), Some("third"));
}

#[test]
fn a_downloaded_choice_never_beats_a_real_change_without_a_base() {
    // B downloads A's choice now, so the file on B is "newer" than all of A's changes.
    for new_account in [false, true] {
        let (cloud, a, mut b) = devices();
        a.choose_core("snes", "older", T1);
        settle(&cloud, [&a, &b]);
        a.choose_core("snes", "newer", T2);
        a.sync_core_choices(&cloud);
        if new_account {
            sign_in(&mut b, "other");
        } else {
            lose_base(&b);
        }
        assert_eq!(b.sync_core_choices(&cloud).pulled, ["snes.json"]);
        assert_eq!(b.chosen_core("snes").as_deref(), Some("newer"));
        assert_eq!(manifest(&cloud).generation, 2, "B sent nothing");

        // What the user picks on B is a real change again, also when it is the old core.
        b.choose_core("snes", "older", T3);
        lose_base(&b);
        assert_eq!(b.sync_core_choices(&cloud).pushed, ["snes.json"]);
        a.sync_core_choices(&cloud);
        assert_eq!(a.chosen_core("snes").as_deref(), Some("older"));
    }
}

#[test]
fn a_downloaded_choice_keeps_its_time_in_another_account() {
    let (cloud, a, mut b) = devices();
    a.choose_core("snes", "older", T1);
    settle(&cloud, [&a, &b]);
    // B carries the choice into an empty account; C made a later one there.
    let other = FakeCloudProvider::new();
    sign_in(&mut b, "other");
    assert_eq!(b.sync_core_choices(&other).pushed, ["snes.json"]);
    assert_eq!(manifest(&other).files["snes.json"].modified_at, T1);
    let c = Pc::for_core_choices("C");
    c.choose_core("snes", "newer", T2);
    settle(&other, [&c, &b]);
    assert_eq!(b.chosen_core("snes").as_deref(), Some("newer"));
    assert_eq!(c.chosen_core("snes").as_deref(), Some("newer"));
}

#[test]
fn a_device_that_does_not_know_the_unit_leaves_it_alone() {
    let (cloud, a, _) = devices();
    a.choose_core("snes", "nostyra_snes", T1);
    a.sync_core_choices(&cloud);
    let kept = || {
        let paths = cloud.paths().into_iter();
        let own = paths.filter(|path| path.starts_with("shared/core-choices/"));
        own.map(|path| (cloud.get(&path), path)).collect::<Vec<_>>()
    };
    let before = kept();
    assert_eq!(before.len(), 2, "manifest and one blob");

    let old = Pc::new("old version");
    let game = old.game("G");
    for save in [&b"one"[..], b"two", b"three"] {
        old.write(&game, "save.srm", save);
        old.sync_ok(&cloud, &game);
    }
    let (index, _) = read_index(&cloud).unwrap();
    assert_eq!(index.units["shared/core-choices"].generation, 1);
    assert_eq!(index.units.len(), 2);
    assert_eq!(kept(), before);
}

#[test]
fn nothing_chosen_writes_nothing() {
    let (cloud, a, b) = devices();
    settle(&cloud, [&a, &b]);
    assert!(cloud.paths().is_empty());
    assert!(cloud.get(INDEX_PATH).is_none());
    assert!(!a.core_choices().local_dir().exists());
}

#[test]
fn only_choice_files_leave_the_folder_and_unknown_ones_are_kept() {
    let (cloud, a, b) = devices();
    let unit = a.core_choices();
    a.choose_core("snes", "nostyra_snes", T1);
    a.write(&unit, "system-from-later.json", br#"{"core":"x","more":1}"#);
    a.write(&unit, "notes.txt", b"mine");
    a.write(&unit, "huge.json", &[b' '; 5000]);
    a.write(&unit, "deeper/snes.json", b"{}");
    let sent = a.sync_core_choices(&cloud);
    assert_eq!(sent.pushed, ["snes.json", "system-from-later.json"]);
    assert_eq!(sent.skipped_large, ["huge.json"]);
    settle(&cloud, [&b, &a]);
    let unknown = "system-from-later.json";
    assert_eq!(
        b.read(&b.core_choices(), unknown),
        a.read(&a.core_choices(), unknown)
    );
    assert_eq!(manifest(&cloud).generation, 1);
}
