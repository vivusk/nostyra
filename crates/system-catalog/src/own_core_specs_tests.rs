//! Our own cores in the registry: beside the default cores, never instead of them,
//! and the lookups that pick a core by choice or by library file.

use crate::*;

const OWN_CORES: [&CoreSpec; 7] = [
    &NOSTYRA_SNES,
    &NOSTYRA_NES,
    &NOSTYRA_GB,
    &NOSTYRA_GBA,
    &NOSTYRA_SEGA,
    &NOSTYRA_ATARI,
    &NOSTYRA_LYNX,
];

fn ids(cores: &[&CoreSpec]) -> Vec<&'static str> {
    cores.iter().map(|core| core.id).collect()
}

#[test]
fn every_system_keeps_a_released_default_core() {
    for system in ALL_SYSTEMS {
        let default = core_for_system(system.id).expect("default core");
        assert_eq!(default.source, CoreSource::Buildbot, "{}", system.id);
        assert!(!default.experimental, "{}", system.id);
        assert_eq!(default.state_stem_prefix, "", "{}", system.id);
    }
}

#[test]
fn own_cores_are_bundled_trials_without_quirks_of_the_old_cores() {
    let bundled: Vec<_> = CORES
        .into_iter()
        .filter(|core| core.source == CoreSource::Bundled)
        .collect();
    assert_eq!(ids(&bundled), ids(&OWN_CORES));
    for core in OWN_CORES {
        assert!(core.experimental, "{}", core.id);
        assert_eq!(core.state_stem_prefix, "nostyra-", "{}", core.id);
        assert_eq!(core.library_stem, format!("{}_libretro", core.id));
        let expected = CoreSpec {
            id: core.id,
            library_stem: core.library_stem,
            display_name: core.display_name,
            systems: core.systems,
            license: "GPL-3.0-or-later",
            source: CoreSource::Bundled,
            experimental: true,
            state_stem_prefix: "nostyra-",
            save_ram_file: core.save_ram_file,
            save_ram_mirror: core.save_ram_mirror,
            rtc_file: core.rtc_file,
            netplay: NetplaySupport::Experimental,
            multitap: core.multitap,
            ..CORE_DEFAULTS
        };
        assert_eq!(*core, expected, "every other field is the default");
    }
}

/// The packaging scripts build and count only what this file lists, so a core missing
/// there would be left out of a release without an error.
#[test]
fn packaging_list_names_every_bundled_core() {
    let mut listed: Vec<_> = include_str!("../../../scripts/own-cores.txt")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split_whitespace().nth(1).unwrap_or(line))
        .collect();
    let mut bundled: Vec<_> = CORES
        .into_iter()
        .filter(|core| core.source == CoreSource::Bundled)
        .map(|core| core.library_stem)
        .collect();
    listed.sort_unstable();
    bundled.sort_unstable();
    assert_eq!(listed, bundled, "scripts/own-cores.txt and CORES differ");
}

#[test]
fn only_three_own_cores_change_where_in_game_saves_go() {
    let special = |core: &&CoreSpec| {
        core.save_ram_file.is_some() || core.save_ram_mirror.is_some() || core.rtc_file.is_some()
    };
    let found: Vec<_> = CORES.into_iter().filter(special).collect();
    assert_eq!(ids(&found), ["nostyra_snes", "nostyra_nes", "nostyra_lynx"]);
    assert_eq!(NOSTYRA_SNES.rtc_file, Some("rtc.nostyra.bin"));
    assert_eq!(NOSTYRA_SNES.save_ram_file, None, "battery RAM is shared");
    assert_eq!(NOSTYRA_LYNX.save_ram_file, Some("content.eeprom"));
    // Handy's content is always named `content`.
    const { assert!(HANDY.stage_content) };
    let mirror = SaveRamMirror::SizedSuffix {
        sizes: &[256, 128],
        prefix: "eeprom",
        mappers: &[16, 159],
    };
    assert_eq!(NOSTYRA_NES.save_ram_mirror, Some(mirror));
}

/// Rooms of our cores are as large as those of the default core, with the same devices.
#[test]
fn online_rooms_are_set_up_as_with_the_default_core() {
    for core in OWN_CORES {
        for system in core.systems {
            let default = core_for_system(system).expect("default core");
            for players in [2, 4] {
                assert_eq!(
                    port_devices_for(core, system, players),
                    port_devices_for(default, system, players),
                    "{system}, {players} players"
                );
                assert!(multitap_options_for(core, system, players).is_empty());
            }
            // Handy is not offered online and says nothing about its one pad.
            if default.netplay != NetplaySupport::No {
                assert_eq!(
                    netplay_max_players(core, system),
                    netplay_max_players(default, system),
                    "{system}"
                );
            }
        }
    }
    assert_eq!(netplay_max_players(&NOSTYRA_LYNX, "lynx"), 1);
}

#[test]
fn cores_of_one_system_never_share_state_names() {
    for system in ALL_SYSTEMS {
        let cores = cores_for_system(system.id);
        for (i, core) in cores.iter().enumerate() {
            assert!(
                cores[i + 1..]
                    .iter()
                    .all(|other| other.state_stem_prefix != core.state_stem_prefix),
                "{}: {} shares its prefix",
                system.id,
                core.id
            );
        }
    }
}

#[test]
fn cores_for_system_lists_the_default_first() {
    let expected = [
        ("snes", ["snes9x", "nostyra_snes"]),
        ("nes", ["mesen", "nostyra_nes"]),
        ("gb", ["mgba", "nostyra_gb"]),
        ("gbc", ["mgba", "nostyra_gb"]),
        ("gba", ["mgba", "nostyra_gba"]),
        ("genesis", ["genesis_plus_gx", "nostyra_sega"]),
        ("sms", ["genesis_plus_gx", "nostyra_sega"]),
        ("gg", ["genesis_plus_gx", "nostyra_sega"]),
        ("sg1000", ["genesis_plus_gx", "nostyra_sega"]),
        ("atari2600", ["stella", "nostyra_atari"]),
        ("atari7800", ["prosystem", "nostyra_atari"]),
        ("lynx", ["handy", "nostyra_lynx"]),
    ];
    for (system, cores) in expected {
        assert_eq!(ids(&cores_for_system(system)), cores, "{system}");
    }
    let own_systems: usize = OWN_CORES.iter().map(|core| core.systems.len()).sum();
    assert_eq!(
        own_systems,
        expected.len(),
        "every own core's system listed"
    );
    assert_eq!(ids(&cores_for_system("psx")), ["pcsx-rearmed"]);
    assert!(cores_for_system("no-such-system").is_empty());
}

#[test]
fn resolve_core_falls_back_to_the_default() {
    let resolved = |system, chosen| resolve_core(system, chosen).map(|core| core.id);
    assert_eq!(resolved("snes", None), Some("snes9x"));
    assert_eq!(resolved("snes", Some("nostyra_snes")), Some("nostyra_snes"));
    assert_eq!(resolved("snes", Some("snes9x")), Some("snes9x"));
    assert_eq!(resolved("snes", Some("no-such-core")), Some("snes9x"));
    assert_eq!(
        resolved("snes", Some("nostyra_nes")),
        Some("snes9x"),
        "a core of another system"
    );
    assert_eq!(resolved("no-such-system", Some("nostyra_snes")), None);
}

#[test]
fn library_files_name_their_core_with_or_without_the_lib_prefix() {
    fn found(system: &str, stem: &str) -> Option<&'static str> {
        core_for_library(system, stem).map(|core| core.id)
    }
    for core in OWN_CORES {
        for system in core.systems {
            assert_eq!(found(system, core.library_stem), Some(core.id));
            let unix = format!("lib{}", core.library_stem);
            assert_eq!(found(system, &unix), Some(core.id));
        }
    }
    assert_eq!(found("snes", "snes9x_libretro"), Some("snes9x"));
    assert_eq!(found("snes", "renamed_core"), None);
    assert_eq!(found("snes", "nostyra_nes_libretro"), None, "other system");
}
