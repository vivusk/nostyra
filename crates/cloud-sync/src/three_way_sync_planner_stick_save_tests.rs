//! The files of one memory stick save always come from one side.

use std::collections::BTreeMap;

use super::*;
use crate::whole_stick_saves::leave_out_saves;

const DATA: &str = "PSP/SAVEDATA/ULUS1/DATA.BIN";
const ICON: &str = "PSP/SAVEDATA/ULUS1/ICON0.PNG";
const SFO: &str = "PSP/SAVEDATA/ULUS1/PARAM.SFO";
const OTHER_DATA: &str = "PSP/SAVEDATA/ULUS2/DATA.BIN";

/// The content of the files that are there.
type Files<'a> = BTreeMap<&'a str, &'a str>;

fn local_side(files: &Files) -> LocalSnapshot {
    let files: Vec<_> = files.iter().map(|(&path, &sha)| (path, sha, 1)).collect();
    snapshot(&files)
}

fn cloud_side(generation: u64, device: &str, files: &Files) -> RemoteManifest {
    let live = files
        .iter()
        .map(|(&path, &sha)| (path, Some((sha, true)), 1));
    manifest(generation, device, &live.collect::<Vec<_>>())
}

/// Plans for a PC that has synced `base` and a cloud that another PC has written since.
fn plan(local: &Files, base_files: &Files, cloud: &Files) -> SyncPlan {
    let base = base(cloud_side(1, ME, base_files));
    let remote = if cloud == base_files {
        base.manifest.clone()
    } else {
        cloud_side(2, OTHER, cloud)
    };
    plan_sync(&local_side(local), Some(&base), Some(&remote), &scope())
}

/// What both sides hold after a full sync with this plan.
fn carried_out<'a>(plan: &SyncPlan, local: &Files<'a>, cloud: &Files<'a>) -> [Files<'a>; 2] {
    assert!(plan.conflicts.is_empty(), "{plan:?}");
    let (mut here, mut there) = (local.clone(), cloud.clone());
    for path in &plan.push {
        let (path, sha) = local.get_key_value(path.as_str()).unwrap();
        there.insert(path, sha);
    }
    for path in &plan.delete_remote {
        there.remove(path.as_str()).unwrap();
    }
    for path in &plan.pull {
        let (path, sha) = cloud.get_key_value(path.as_str()).unwrap();
        here.insert(path, sha);
    }
    for path in &plan.delete_local {
        here.remove(path.as_str()).unwrap();
    }
    [here, there]
}

fn kinds(plan: &SyncPlan) -> Vec<(&str, ConflictKind)> {
    let conflicts = plan.conflicts.iter();
    conflicts.map(|c| (c.path.as_str(), c.kind)).collect()
}

#[test]
fn changes_to_different_files_of_one_save_are_one_conflict() {
    use ConflictKind::*;
    let base = Files::from([(DATA, "a"), (ICON, "i"), (SFO, "a"), (OTHER_DATA, "o")]);
    let mut local = base.clone();
    local.insert(DATA, "here");
    let mut cloud = base.clone();
    cloud.insert(SFO, "there");
    let both = plan(&local, &base, &cloud);
    assert_eq!(kinds(&both), [(DATA, BothChanged), (SFO, BothChanged)]);
    assert!(both.push.is_empty() && both.pull.is_empty() && both.unchanged_remote);
    let kept = apply_choice(both.clone(), Choice::KeepLocal);
    assert_eq!(
        (&kept.push, kept.from_conflict.len()),
        (&vec![DATA.into(), SFO.into()], 2)
    );
    assert_eq!(
        carried_out(&kept, &local, &cloud),
        [local.clone(), local.clone()]
    );
    let used = apply_choice(both, Choice::UseRemote);
    assert_eq!(used.pull, [DATA, SFO]);
    assert_eq!(
        carried_out(&used, &local, &cloud),
        [cloud.clone(), cloud.clone()]
    );
}

#[test]
fn files_of_one_side_and_deletions_follow_the_answer_too() {
    use ConflictKind::*;
    // Here: ICON0 deleted. There: DATA changed, PARAM deleted, a new file.
    let new = "psp/savedata/ulus1/NEW.BIN";
    let base = Files::from([(DATA, "a"), (ICON, "i"), (SFO, "a")]);
    let local = Files::from([(DATA, "a"), (SFO, "a")]);
    let cloud = Files::from([(DATA, "b"), (ICON, "i"), (new, "n")]);
    let both = plan(&local, &base, &cloud);
    let want = [
        (DATA, BothChanged),
        (ICON, LocalDeletedRemoteChanged),
        (SFO, LocalChangedRemoteDeleted),
        (new, LocalDeletedRemoteChanged),
    ];
    assert_eq!(kinds(&both), want);
    let kept = apply_choice(both.clone(), Choice::KeepLocal);
    assert_eq!(
        carried_out(&kept, &local, &cloud),
        [local.clone(), local.clone()]
    );
    let used = apply_choice(both, Choice::UseRemote);
    assert_eq!(
        carried_out(&used, &local, &cloud),
        [cloud.clone(), cloud.clone()]
    );
}

#[test]
fn different_saves_changed_on_different_sides_need_no_question() {
    let base = Files::from([(DATA, "a"), (ICON, "i"), (SFO, "a"), (OTHER_DATA, "o")]);
    let local = Files::from([(DATA, "b"), (SFO, "b"), (OTHER_DATA, "o")]);
    let mut cloud = base.clone();
    cloud.insert(OTHER_DATA, "p");
    let plan = plan(&local, &base, &cloud);
    let both = Files::from([(DATA, "b"), (SFO, "b"), (OTHER_DATA, "p")]);
    assert_eq!(carried_out(&plan, &local, &cloud), [both.clone(), both]);
}

/// Everything else in a save folder is still decided file by file.
#[test]
fn other_folders_are_not_saves() {
    for folder in ["User/GC/USA", "PSP/GAME/ULUS1", "PSP/SYSTEM/X"] {
        let (a, b) = (format!("{folder}/A"), format!("{folder}/B"));
        let base = Files::from([(&*a, "1"), (&*b, "1")]);
        let local = Files::from([(&*a, "2"), (&*b, "1")]);
        let cloud = Files::from([(&*a, "1"), (&*b, "2")]);
        let plan = plan(&local, &base, &cloud);
        assert_eq!((&plan.push, &plan.pull), (&vec![a], &vec![b]));
    }
}

#[test]
fn a_save_that_is_left_out_stays_as_it_is_on_both_sides() {
    let base = Files::from([(DATA, "a"), (OTHER_DATA, "o")]);
    let local = Files::from([(DATA, "b"), (SFO, "b"), (OTHER_DATA, "p")]);
    let cloud = Files::from([(DATA, "c"), (ICON, "c"), (OTHER_DATA, "o")]);
    let mut plan = plan(&local, &base, &cloud);
    assert_eq!(plan.conflicts.len(), 3);
    leave_out_saves(&mut plan, &["PSP/SAVEDATA/ULUS1".to_string()].into());
    assert!(plan.conflicts.is_empty() && !plan.unchanged_remote);
    assert_eq!(plan.push, [OTHER_DATA]);
}

/// Same numbers at every run (xorshift).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Many histories of a base and what two sides made of it: whatever the plan does by
/// itself and whatever the answer is, both sides end up with the same files, and those of
/// each save are the ones that one side had before.
#[test]
fn after_any_answer_every_save_is_the_one_of_one_side() {
    const SAVES: [&str; 3] = [
        "PSP/SAVEDATA/ULUS1/",
        "PSP/SAVEDATA/ULUS2/",
        "PSP/GAME/NOSTYRA/",
    ];
    let of = |files: &Files, save: &str| -> Vec<(String, String)> {
        let files = files.iter().filter(|(path, _)| path.starts_with(save));
        files
            .map(|(path, sha)| (path.to_string(), sha.to_string()))
            .collect()
    };
    let paths: Vec<String> = SAVES
        .iter()
        .flat_map(|save| ["A", "B", "C", "sub/D"].map(|name| format!("{save}{name}")))
        .chain(["save.srm".into(), "User/x".into()])
        .collect();
    let mut dice = Dice(0x2612_2623_2150_5350);
    let (mut asked, mut not_asked) = (0, 0);
    for round in 0..20_000 {
        let content = |dice: &mut Dice| ["a", "b", "c"].get(dice.roll(4) as usize).copied();
        let mut base_files = Files::new();
        for path in &paths {
            base_files.extend(content(&mut dice).map(|sha| (path.as_str(), sha)));
        }
        let mut sides = [base_files.clone(), base_files.clone()];
        for side in &mut sides {
            for path in &paths {
                if dice.roll(5) == 0 {
                    match content(&mut dice) {
                        Some(sha) => side.insert(path, sha),
                        None => side.remove(path.as_str()),
                    };
                }
            }
        }
        let [local, cloud] = sides;
        let snapshot = local_side(&local);
        // Files that are gone from the cloud: some leave a tombstone, some do not.
        let mut remote = cloud_side(2, OTHER, &cloud);
        for path in &paths {
            if !cloud.contains_key(path.as_str()) && dice.roll(2) == 0 {
                let gone = manifest(1, OTHER, &[(path, Some(("z", false)), 1)]);
                remote.files.extend(gone.files);
            }
        }
        // A known base, one of a lost race, or none.
        let base = match dice.roll(4) {
            0 => None,
            1 => Some(base(cloud_side(2, ME, &base_files))),
            _ => Some(base(cloud_side(1, ME, &base_files))),
        };
        let plan = plan_sync(&snapshot, base.as_ref(), Some(&remote), &scope());
        let about = |path: &str| plan.conflicts.iter().any(|c| c.path.starts_with(path));
        for choice in [Choice::KeepLocal, Choice::UseRemote] {
            let solved = apply_choice(plan.clone(), choice);
            let [here, there] = carried_out(&solved, &local, &cloud);
            assert_eq!(here, there, "round {round} {choice:?}");
            for save in SAVES {
                let (was_here, was_there) = (of(&local, save), of(&cloud, save));
                let now = of(&here, save);
                let wants = match (about(save), choice) {
                    (true, Choice::KeepLocal) => now == was_here,
                    (true, Choice::UseRemote) => now == was_there,
                    (false, _) => now == was_here || now == was_there,
                };
                assert!(wants, "round {round} {choice:?} {save}: {now:?}");
            }
        }
        // A question only where both sides have something to say, and always there. The
        // stick changes nothing for the two files that are not on it.
        if base.is_some_and(|base| base.manifest.generation == 1) && !local.is_empty() {
            for group in SAVES.into_iter().chain(["save.srm", "User/x"]) {
                let changed = |side: &Files| {
                    let mut paths = paths.iter().filter(|path| path.starts_with(group));
                    paths.any(|path| {
                        let path = path.as_str();
                        local.get(path) != cloud.get(path) && side.get(path) != base_files.get(path)
                    })
                };
                let wants = changed(&local) && changed(&cloud);
                assert_eq!(about(group), wants, "round {round} {group}");
                *(if wants { &mut asked } else { &mut not_asked }) += 1;
            }
        }
    }
    assert!(asked > 1000 && not_asked > 1000, "{asked} {not_asked}");
}
