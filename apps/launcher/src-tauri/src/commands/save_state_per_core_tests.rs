//! One save folder, two cores: each sees, resumes and deletes only its own states.

use super::*;
use crate::commands::core_resolution::chosen_core_in;
use crate::commands::core_resolution::tests::{add_library, scratch};
use crate::commands::resume_point::read_resume_point;
use crate::commands::save_state_commands::{delete_slot_files, list_slots, listed_core_prefix};
use crate::commands::state_load_rule::StateLoadRule;
use ipc_protocol::StateSidecar;
use system_catalog::NOSTYRA_SNES;

/// All cores of the system keep their states in `dir`, as on the desktop.
fn count_other_states(dir: &Path, system_id: &str, used_prefix: &str) -> Vec<OtherCoreStates> {
    count_states_of_others(system_id, used_prefix, |_| Ok(Some(dir.to_owned()))).unwrap()
}

const OWN_FILES: [&str; 5] = [
    "nostyra-slot1.state",
    "nostyra-slot1.json",
    "nostyra-slot1.png",
    "nostyra-auto.state",
    "nostyra-auto.json",
];
const DEFAULT_FILES: [&str; 3] = ["slot1.state", "slot1.json", "slot1.png"];

fn write_states(dir: &Path) {
    for (names, core_name) in [
        (&DEFAULT_FILES[..], "Snes9x"),
        (&OWN_FILES[..], "nostyra_snes"),
    ] {
        let sidecar = serde_json::to_vec(&StateSidecar {
            core_name: core_name.into(),
            ..StateSidecar::default()
        })
        .unwrap();
        for name in names {
            std::fs::write(dir.join(name), &sidecar).unwrap();
        }
    }
}

/// The state rule of the core that plays SNES with `chosen` stored.
fn rule(chosen: &str, core_present: bool) -> StateLoadRule {
    let data = scratch();
    if core_present {
        add_library(data.path(), &NOSTYRA_SNES);
    }
    config_layers::write_core_choice(data.path(), "snes", chosen).unwrap();
    let dirs = [data.path().to_path_buf()];
    let core = chosen_core_in(data.path(), &dirs, "snes").unwrap().core;
    StateLoadRule::for_core(core, None, None)
}

fn core_names(dir: &Path, rule: &StateLoadRule) -> Vec<(String, String)> {
    list_slots(dir, rule)
        .into_iter()
        .map(|slot| {
            assert_eq!(slot.incompatible_reason, None);
            (slot.slot.to_string(), slot.core_name.unwrap())
        })
        .collect()
}

fn pair(slot: &str, core: &str) -> (String, String) {
    (slot.to_owned(), core.to_owned())
}

#[test]
fn each_core_lists_its_own_save_states_and_counts_the_others() {
    let temp = scratch();
    let dir = temp.path();
    write_states(dir);
    let others = |rule: &StateLoadRule| count_other_states(dir, "snes", rule.state_stem_prefix);

    let default = rule("snes9x", true);
    assert_eq!(core_names(dir, &default), [pair("1", "Snes9x")]);
    let own_kept = [OtherCoreStates {
        core_name: "Nostyra SNES",
        count: 2,
    }];
    assert_eq!(others(&default), own_kept);

    let own = rule("nostyra_snes", true);
    assert_eq!(
        core_names(dir, &own),
        [pair("auto", "nostyra_snes"), pair("1", "nostyra_snes")]
    );
    let thumbnail = list_slots(dir, &own)[1].thumbnail_path.clone().unwrap();
    assert!(thumbnail.ends_with("nostyra-slot1.png"), "{thumbnail}");
    assert_eq!(
        others(&own),
        [OtherCoreStates {
            core_name: "Snes9x",
            count: 1
        }]
    );

    // The chosen core is not here: the standard core's states, ours are only counted.
    let fallback = rule("nostyra_snes", false);
    assert_eq!(core_names(dir, &fallback), [pair("1", "Snes9x")]);
    assert_eq!(others(&fallback), own_kept);
}

#[test]
fn deleting_a_save_state_leaves_the_other_cores_files() {
    let temp = scratch();
    let dir = temp.path();
    let slot = StateSlotId::Numbered(1);
    write_states(dir);
    delete_slot_files(dir, rule("nostyra_snes", true).state_stem_prefix, slot).unwrap();
    assert!(OWN_FILES[..3].iter().all(|name| !dir.join(name).exists()));
    assert!(OWN_FILES[3..].iter().all(|name| dir.join(name).exists()));
    assert!(DEFAULT_FILES.iter().all(|name| dir.join(name).exists()));
    write_states(dir);
    delete_slot_files(dir, rule("snes9x", true).state_stem_prefix, slot).unwrap();
    assert!(DEFAULT_FILES.iter().all(|name| !dir.join(name).exists()));
    assert!(OWN_FILES.iter().all(|name| dir.join(name).exists()));
}

/// A choice synced from another device arrives while the list is open.
#[test]
fn deleting_from_a_list_of_the_former_core_is_refused() {
    let (temp, data) = (scratch(), scratch());
    add_library(data.path(), &NOSTYRA_SNES);
    let dirs = [data.path().to_path_buf()];
    let plays = || chosen_core_in(data.path(), &dirs, "snes").unwrap().core;
    config_layers::write_core_choice(data.path(), "snes", "snes9x").unwrap();
    write_states(temp.path());
    let list = || {
        let rule = StateLoadRule::for_core(plays(), None, None);
        list_slots(temp.path(), &rule)
    };
    let shown = list().pop().unwrap();
    assert_eq!(
        (shown.slot, shown.core_id),
        (StateSlotId::Numbered(1), "snes9x")
    );

    config_layers::write_core_choice(data.path(), "snes", "nostyra_snes").unwrap();
    let refused = listed_core_prefix(Some(plays()), shown.core_id).unwrap_err();
    assert_eq!(refused.kind, "invalid");
    // The list read again names the core whose files Delete then takes.
    let fresh = list().pop().unwrap();
    let prefix = listed_core_prefix(Some(plays()), fresh.core_id).unwrap();
    assert_eq!(prefix, NOSTYRA_SNES.state_stem_prefix);

    // An unknown system has no core; its list says so.
    assert_eq!(listed_core_prefix(None, "").unwrap(), "");
    assert!(listed_core_prefix(None, "snes9x").is_err());
}

#[test]
fn resume_point_is_the_one_of_the_core_that_plays() {
    let temp = scratch();
    let dir = temp.path();
    write_states(dir);
    let resumes = |chosen, present| read_resume_point(dir, None, &rule(chosen, present)).is_some();
    assert!(resumes("nostyra_snes", true));
    assert!(!resumes("snes9x", true), "no auto.* of its own");
    assert!(!resumes("nostyra_snes", false), "fallback: not ours");
}

#[test]
fn no_other_core_no_count() {
    let temp = scratch();
    write_states(temp.path());
    assert!(count_other_states(temp.path(), "no-such-system", "").is_empty());
}

/// On a phone Mesen has a private folder, our core the save folder: each is counted where
/// it is, and a file of Mesen's name in the save folder is not one of this device's states.
#[test]
fn mobile_other_core_states_are_counted_in_the_folder_of_each_core() {
    use crate::mobile_resume_location::{private_state_dir, resume_location};
    use system_catalog::NOSTYRA_NES;

    let data = scratch();
    let root = data.path();
    let target = GameDataTarget {
        system: "nes".into(),
        rom_path: "roms/Game.nes".into(),
        content_sha1: "aa11".into(),
        missing: false,
    };
    let saves = target.saves_dir(root).unwrap();
    let private = private_state_dir(root, &target, "owner-a");
    let write = |dir: &Path, names: &[&str]| {
        std::fs::create_dir_all(dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), b"state").unwrap();
        }
    };
    write(
        &private,
        &["slot0.state", "slot5.state", "auto.state", "auto.png"],
    );
    write(&saves, &["slot1.state", "nostyra-slot2.state"]);
    let others = |used_prefix: &str| {
        let found = count_states_of_others("nes", used_prefix, |core| {
            let account = || Ok::<_, ()>(Some("owner-a".to_owned()));
            let location = resume_location(root, &target, core, account).unwrap();
            Ok(location.map(|location| location.into_folder()))
        });
        let found = found.unwrap().into_iter();
        found.map(|o| (o.core_name, o.count)).collect::<Vec<_>>()
    };
    assert_eq!(others(NOSTYRA_NES.state_stem_prefix), [("Mesen", 3)]);
    assert_eq!(others(""), [("Nostyra NES", 1)]);
}
