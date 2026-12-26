//! Saves of several files on a PSP memory stick, between devices: always whole.

use crate::conflict_choice::Choice;
use crate::providers::fake_cloud_provider::{FakeCloudProvider, FakeOp};
use crate::sync_outcome::{SyncOptions, SyncStatus, SyncUnitError};
use crate::sync_test_harness::{local_folder, Pc};
use crate::sync_unit::SyncUnit;
use crate::CloudStorageProvider;

const DATA: &str = "PSP/SAVEDATA/ULUS1/DATA.BIN";
const ICON: &str = "PSP/SAVEDATA/ULUS1/ICON0.PNG";
const SFO: &str = "PSP/SAVEDATA/ULUS1/PARAM.SFO";
const NEW: &str = "PSP/SAVEDATA/ULUS1/NEW.BIN";
const ALL: [&str; 4] = [DATA, ICON, SFO, NEW];

type Save = [Option<&'static [u8]>; 4];

fn save_of(pc: &Pc, unit: &SyncUnit) -> [Option<Vec<u8>>; 4] {
    ALL.map(|path| pc.read(unit, path))
}

fn assert_save(pc: &Pc, unit: &SyncUnit, want: Save) {
    assert_eq!(save_of(pc, unit), want.map(|file| file.map(<[u8]>::to_vec)));
}

/// What A and B make of the save that they had in common.
const FROM_A: Save = [Some(b"A data"), None, Some(b"sfo"), Some(b"A new")];
const FROM_B: Save = [Some(b"data"), Some(b"icon"), Some(b"B sfo"), None];

/// A has changed one file, deleted one and added one, and that is in the cloud; B has
/// changed another one.
fn diverged(cloud: &dyn CloudStorageProvider) -> [(Pc, SyncUnit); 2] {
    let (a, b) = (Pc::new("PC-A"), Pc::new("PC-B"));
    let (ua, ub) = (a.game("G"), b.game("G"));
    a.write(&ua, DATA, b"data");
    a.write(&ua, ICON, b"icon");
    a.write(&ua, SFO, b"sfo");
    a.sync_ok(cloud, &ua);
    b.sync_ok(cloud, &ub);
    a.write(&ua, DATA, b"A data");
    a.remove(&ua, ICON);
    a.write(&ua, NEW, b"A new");
    a.sync_ok(cloud, &ua);
    b.write(&ub, SFO, b"B sfo");
    [(a, ua), (b, ub)]
}

#[test]
fn each_answer_leaves_one_whole_save_on_all_devices() {
    for (choice, winner, side) in [
        (Choice::KeepLocal, FROM_B, "cloud"),
        (Choice::UseRemote, FROM_A, "local"),
    ] {
        for before_play in [false, true] {
            let (_dir, cloud) = local_folder();
            let [(a, ua), (b, ub)] = diverged(&cloud);
            let options = if before_play {
                SyncOptions::pull_only()
            } else {
                SyncOptions::both()
            };
            let asked = b.sync(&cloud, &ub, options).unwrap();
            assert_eq!(asked.status, SyncStatus::NeedsChoice);
            assert_eq!(asked.conflicts.len(), 4);
            assert_save(&b, &ub, FROM_B);

            let done = b.sync(&cloud, &ub, options.with_choice(choice)).unwrap();
            assert_eq!(done.status, SyncStatus::Synced);
            assert_save(&b, &ub, winner);
            b.sync_ok(&cloud, &ub);
            a.sync_ok(&cloud, &ua);
            let c = Pc::new("PC-C");
            let uc = c.game("G");
            c.sync_ok(&cloud, &uc);
            for (pc, unit) in [(&a, &ua), (&b, &ub), (&c, &uc)] {
                assert_save(pc, unit, winner);
                assert!(pc.sync_ok(&cloud, unit).committed_generation.is_none());
            }
            // The other side is kept as a whole, but for what both had.
            let kept = |path| b.backup_of(&ub, side, path);
            let lost = if side == "cloud" { FROM_A } else { FROM_B };
            for (path, file) in ALL.iter().zip(lost) {
                assert_eq!(kept(path).as_deref(), file, "{side} {path}");
            }
        }
    }
}

/// The deferred answer is not carried out on a save that has changed in the cloud since.
#[test]
fn a_new_change_before_the_deferred_push_is_asked_about_again() {
    let (_dir, cloud) = local_folder();
    let [(a, ua), (b, ub)] = diverged(&cloud);
    let keep = SyncOptions::pull_only().with_choice(Choice::KeepLocal);
    b.sync(&cloud, &ub, keep).unwrap();
    a.write(&ua, NEW, b"A newer");
    a.sync_ok(&cloud, &ua);
    let asked = b.sync(&cloud, &ub, SyncOptions::both()).unwrap();
    assert_eq!(asked.status, SyncStatus::NeedsChoice);
    assert_eq!(asked.conflicts.len(), 4);
    b.sync_choosing(&cloud, &ub, Choice::UseRemote);
    let from_a = [FROM_A[0], FROM_A[1], FROM_A[2], Some(&b"A newer"[..])];
    assert_save(&b, &ub, from_a);
}

/// One file of the save cannot be replaced: the others get back what they had, and the
/// next sync asks the same question.
#[test]
fn a_save_that_cannot_be_replaced_as_a_whole_stays_as_it_was() {
    let (_dir, cloud) = local_folder();
    let [(_, _), (b, ub)] = diverged(&cloud);
    let in_the_way = b.path(&ub, NEW);
    std::fs::create_dir(&in_the_way).unwrap();
    let done = b.sync_choosing(&cloud, &ub, Choice::UseRemote);
    assert!(done.pulled.is_empty() && done.deleted_local.is_empty());
    assert_eq!(done.skipped_busy.len(), 4);
    assert_save(&b, &ub, FROM_B);
    std::fs::remove_dir(&in_the_way).unwrap();
    let asked = b.sync(&cloud, &ub, SyncOptions::both()).unwrap();
    assert_eq!(asked.conflicts.len(), 4);
    b.sync_choosing(&cloud, &ub, Choice::UseRemote);
    assert_save(&b, &ub, FROM_A);
}

#[test]
fn an_interrupted_write_stops_the_sync_of_the_game() {
    let fake = FakeCloudProvider::new();
    let [(_, _), (mut b, ub)] = diverged(&fake);
    for name in ["complete.nostyra.tmp", "memory-stick.web.tmp"] {
        b.write(&ub, name, b"...");
        fake.clear_calls();
        for android in [false, true] {
            b.scope.android = android;
            for options in [SyncOptions::pull_only(), SyncOptions::both()] {
                let options = options.with_choice(Choice::UseRemote);
                let error = b.sync(&fake, &ub, options).unwrap_err();
                assert!(matches!(error, SyncUnitError::InterruptedSave), "{error}");
                let text = "A save was interrupted. Start the game once, then sync.";
                assert_eq!(error.to_string(), text);
            }
        }
        b.scope.android = false;
        assert!(fake.calls().is_empty());
        assert_save(&b, &ub, FROM_B);
        b.remove(&ub, name);
    }
    b.sync_choosing(&fake, &ub, Choice::UseRemote);
    assert_save(&b, &ub, FROM_A);
}

/// The copies before a core switch and the drafts of the core never leave the device.
#[test]
fn copies_and_drafts_are_not_synced() {
    let fake = FakeCloudProvider::new();
    let a = Pc::new("PC-A");
    let ua = a.game("G");
    a.write(&ua, DATA, b"data");
    a.write(&ua, &format!("{DATA}.nostyra.tmp"), b"da");
    let copy = format!("{}.before-import-x", DATA.replace('/', "%2F"));
    a.write(&ua, &copy, b"old");
    a.write(&ua, &format!("{copy}.tmp"), b"old");
    assert_eq!(a.sync_ok(&fake, &ua).pushed, [DATA]);
}

/// Another device has written a name with letters of another size. On most computers that
/// is the same file, so no answer could leave one whole save: it is not touched.
#[test]
fn a_save_with_a_name_in_other_letters_is_left_alone() {
    let fake = FakeCloudProvider::new();
    let (a, b) = (Pc::new("PC-A"), Pc::new("PC-B"));
    let (ua, ub) = (a.game("G"), b.game("G"));
    a.write(&ua, "PSP/SAVEDATA/ULUS1/data.bin", b"A data");
    a.write(&ua, SFO, b"A sfo");
    a.write(&ua, "PSP/SAVEDATA/ULUS2/DATA.BIN", b"A 2");
    a.sync_ok(&fake, &ua);
    b.write(&ub, DATA, b"B data");
    b.write(&ub, SFO, b"B sfo");
    b.write(&ub, "PSP/SAVEDATA/ULUS3/DATA.BIN", b"B 3");
    for _ in 0..2 {
        let done = b.sync_ok(&fake, &ub);
        assert!(done
            .pushed
            .iter()
            .chain(&done.pulled)
            .all(|path| !path.contains("ULUS1")));
        assert_eq!(b.read(&ub, SFO).unwrap(), b"B sfo");
        assert_eq!(b.read(&ub, "PSP/SAVEDATA/ULUS2/DATA.BIN").unwrap(), b"A 2");
        a.sync_ok(&fake, &ua);
        assert_eq!(a.read(&ua, SFO).unwrap(), b"A sfo");
        assert_eq!(a.read(&ua, "PSP/SAVEDATA/ULUS3/DATA.BIN").unwrap(), b"B 3");
    }
    // Once the names agree, it is a conflict like every other.
    b.remove(&ub, DATA);
    b.write(&ub, "PSP/SAVEDATA/ULUS1/data.bin", b"B data");
    let asked = b.sync(&fake, &ub, SyncOptions::both()).unwrap();
    assert_eq!(asked.conflicts.len(), 2);
}

/// A commit that fails after some uploads leaves the old save in the cloud.
#[test]
fn a_push_that_stops_half_way_shows_nobody_a_mixed_save() {
    let fake = FakeCloudProvider::new();
    let [(a, ua), (b, ub)] = diverged(&fake);
    let error = crate::CloudError::Other("stopped".into());
    fake.fail_next(Some(FakeOp::Write), SFO, error, 1);
    let keep = SyncOptions::both().with_choice(Choice::KeepLocal);
    assert!(b.sync(&fake, &ub, keep).is_err());
    a.sync_ok(&fake, &ua);
    assert_save(&a, &ua, FROM_A);
    b.sync_choosing(&fake, &ub, Choice::KeepLocal);
    a.sync_ok(&fake, &ua);
    assert_save(&a, &ua, FROM_B);
}
