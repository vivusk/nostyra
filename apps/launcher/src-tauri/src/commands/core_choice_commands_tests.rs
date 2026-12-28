//! Settings view and storing of core choices, with stub libraries.

use super::*;
use crate::commands::core_resolution::tests::{add_library, scratch};
use system_catalog::{CoreSource, CORES, NOSTYRA_SNES};

fn choice(choices: &[SystemCoreChoice], system: &str) -> SystemCoreChoice {
    let found = choices.iter().find(|choice| choice.system_id == system);
    found.unwrap_or_else(|| panic!("{system}")).clone()
}

#[test]
fn lists_the_systems_our_cores_play_with_ours_first() {
    let (data, cores) = (scratch(), scratch());
    add_library(cores.path(), &NOSTYRA_SNES);
    let choices = core_choices_in(data.path(), &[cores.path().to_path_buf()]);
    let listed: Vec<&str> = choices.iter().map(|choice| choice.system_id).collect();
    let expected: Vec<&str> = DISPLAY_ORDER
        .iter()
        .map(|system| system.id)
        .filter(|id| {
            CORES
                .iter()
                .any(|core| core.source == CoreSource::Bundled && core.systems.contains(id))
        })
        .collect();
    assert_eq!(listed, expected);
    assert_eq!(listed.len(), 20);
    for choice in &choices {
        // Ours plays where this copy of the app has it, else the standard core.
        let cores = cores_for_system(choice.system_id);
        let has_ours = choice.system_id == "snes";
        let [ours, standard] = cores[..] else {
            panic!("two cores: {}", choice.system_id)
        };
        let default = if has_ours { ours } else { standard };
        assert_eq!(choice.effective_core_id, default.id, "nothing chosen yet");
        assert_eq!(choice.stored_core_id, None);
        assert_eq!(choice.unavailable, None);
        let listed: Vec<_> = choice.options.iter().map(|option| option.core_id).collect();
        assert_eq!(listed, [ours.id, standard.id]);
        for option in &choice.options {
            assert_eq!(option.is_default, option.core_id == default.id);
        }
        assert_eq!(choice.options[0].available, has_ours, "no file elsewhere");
        assert!(choice.options[1].available, "downloadable on Play");
    }
    let snes = serde_json::to_value(choice(&choices, "snes")).unwrap();
    assert_eq!(
        snes["options"][0],
        serde_json::json!({
            "coreId": "nostyra_snes",
            "displayName": "Nostyra SNES",
            "isDefault": true,
            "experimental": true,
            "available": true,
        })
    );
}

#[test]
fn a_core_that_went_away_is_shown_as_unavailable() {
    let (data, none) = (scratch(), scratch());
    let dirs = [none.path().to_path_buf()];
    config_layers::write_core_choice(data.path(), "snes", "nostyra_snes").unwrap();
    // One option only, but the user must still see (and can leave) an unusable choice.
    config_layers::write_core_choice(data.path(), "n64", "from_newer").unwrap();
    let choices = core_choices_in(data.path(), &dirs);
    let snes = choice(&choices, "snes");
    assert_eq!(snes.stored_core_id.as_deref(), Some("nostyra_snes"));
    assert_eq!(snes.effective_core_id, "snes9x");
    let wanted = snes.unavailable.unwrap();
    assert_eq!(
        (wanted.id.as_str(), wanted.display_name.as_str()),
        ("nostyra_snes", "Nostyra SNES")
    );
    assert_eq!(
        choice(&choices, "n64").unavailable.unwrap().display_name,
        "from_newer"
    );
}

#[test]
fn stores_only_usable_cores_of_the_system() {
    let (data, cores) = (scratch(), scratch());
    add_library(cores.path(), &NOSTYRA_SNES);
    let dirs = [cores.path().to_path_buf()];
    let set = |system, core| store_choice(data.path(), &dirs, system, core);
    let stored = |system| config_layers::read_core_choice(data.path(), system);
    for (system, core) in [
        ("snes", "no_such_core"),
        ("snes", "mesen"),
        ("nes", "nostyra_snes"),
        ("no-such-system", "snes9x"),
        ("nes", "nostyra_nes"), // plays it, but this copy has no file
    ] {
        assert_eq!(set(system, core).unwrap_err().kind, "invalid", "{core}");
        assert_eq!(stored(system), None);
    }
    // The standard core may be chosen before it is downloaded.
    set("snes", "snes9x").unwrap();
    assert_eq!(stored("snes").as_deref(), Some("snes9x"));
    let choices = core_choices_in(data.path(), &dirs);
    assert_eq!(choice(&choices, "snes").effective_core_id, "snes9x");
    // Back to the default stores its id, too.
    set("snes", "nostyra_snes").unwrap();
    assert_eq!(stored("snes").as_deref(), Some("nostyra_snes"));
}

#[test]
fn mobile_choices_are_the_cores_the_app_ships() {
    let data = scratch();
    config_layers::write_core_choice(data.path(), "ps2", "from_newer").unwrap();
    let choices = mobile_core_choices(data.path());
    assert_eq!(choices.len(), 13, "a system not on mobile is never listed");
    for choice in &choices {
        assert!(choice.options.iter().all(|option| option.available));
        assert!(choice.options[0].is_default);
        assert_eq!(choice.effective_core_id, choice.options[0].core_id);
    }
    let set = |system, core| store_mobile_choice(data.path(), system, core);
    for (system, core) in [("ps2", "pcsx2"), ("nes", "nostyra_snes"), ("nes", "x")] {
        assert_eq!(set(system, core).unwrap_err().kind, "invalid", "{core}");
    }
    assert_eq!(
        config_layers::read_core_choice(data.path(), "ps2").as_deref(),
        Some("from_newer")
    );
    set("nes", "mesen").unwrap();
    let nes = choice(&mobile_core_choices(data.path()), "nes");
    assert_eq!(nes.effective_core_id, "mesen");
}
