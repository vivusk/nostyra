//! Our own cores in the registry: beside the default cores, never instead of them,
//! and the lookups that pick a core by choice or by library file.

use crate::*;

const OWN_CORES: [&CoreSpec; 14] = [
    &NOSTYRA_SNES,
    &NOSTYRA_NES,
    &NOSTYRA_GB,
    &NOSTYRA_GBA,
    &NOSTYRA_SEGA,
    &NOSTYRA_ATARI,
    &NOSTYRA_LYNX,
    &NOSTYRA_PSX,
    &NOSTYRA_NDS,
    &NOSTYRA_N64,
    &NOSTYRA_DREAMCAST,
    &NOSTYRA_PSP,
    &NOSTYRA_GAMECUBE,
    &NOSTYRA_PS2,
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
    assert!(!CORE_DEFAULTS.copies_game_file());
    for core in OWN_CORES {
        assert!(core.experimental, "{}", core.id);
        assert!(core.copies_game_file(), "{}", core.id);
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
            netplay: core.netplay,
            multitap: core.multitap,
            memory_cards: core.memory_cards,
            savestates: core.savestates,
            max_state_bytes: core.max_state_bytes,
            visible_save_file: core.visible_save_file,
            other_visible_save_file: core.other_visible_save_file,
            card_file_endings: core.card_file_endings,
            unsettled_save_ram: core.unsettled_save_ram,
            analog_sticks: core.analog_sticks,
            extra_pad_actions: core.extra_pad_actions,
            rumble: core.rumble,
            rewind_buffer_mb: core.rewind_buffer_mb,
            player_options: core.player_options,
            lid: core.lid,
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

/// The third word there keeps a core out of packages: `jit` out of that for iOS, because it
/// translates code, `desktop` out of all but the desktop's.
#[test]
fn packaging_list_marks_the_cores_that_some_packages_leave_out() {
    let marked: Vec<_> = include_str!("../../../scripts/own-cores.txt")
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.len() > 2 && words[0] != "#")
        .map(|words| (words[1], words[2]))
        .collect();
    let in_list = |list: &[&CoreSpec], core: &CoreSpec| list.iter().any(|own| own.id == core.id);
    let word = |core: &CoreSpec| match () {
        () if !in_list(ANDROID_OWN_CORES, core) => Some((core.library_stem, "desktop")),
        () if !in_list(IOS_OWN_CORES, core) => Some((core.library_stem, "jit")),
        () => None,
    };
    let expected: Vec<_> = OWN_CORES.into_iter().filter_map(word).collect();
    assert_eq!(marked, expected);
    assert_eq!(expected.len(), 2);
}

/// What the menu offers is what the core declares: a core ignores a key or a value that it
/// does not know, so a misspelt one would do nothing without a word.
#[test]
fn player_options_are_spelt_as_in_the_core() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for core in OWN_CORES {
        let lid = core.lid.map(|lid| (lid.key, vec![lid.open, lid.closed]));
        let options = core.player_options.iter();
        let options = options.map(|o| (o.key, o.values.iter().map(|(value, _)| *value).collect()));
        for (key, values) in options.chain(lid) {
            let file = crates
                .join(core.id.replace('_', "-"))
                .join("src/libretro_core.rs");
            let source = std::fs::read_to_string(&file).expect("the core's source");
            assert!(source.contains(&format!("c\"{key}\"")), "{key}");
            assert!(
                source.contains(&format!("; {}\"", values.join("|"))),
                "{key}"
            );
        }
    }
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
    // Not online, and in their own rooms all four controllers are plugged in anyway.
    let without_rooms = [&NOSTYRA_DREAMCAST, &NOSTYRA_GAMECUBE, &NOSTYRA_PS2];
    for core in without_rooms {
        assert_eq!(core.netplay, NetplaySupport::No);
    }
    for core in OWN_CORES
        .into_iter()
        .filter(|core| without_rooms.iter().all(|without| without.id != core.id))
    {
        for system in core.systems {
            let default = core_for_system(system).expect("default core");
            for players in [2, 4] {
                assert_eq!(
                    port_devices_for(core, system, players),
                    port_devices_for(default, system, players),
                    "{system}, {players} players"
                );
                // A core option has a name of its own in each core, and the same value.
                let value = |core| {
                    let options = multitap_options_for(core, system, players);
                    options.first().map(|(_, value)| *value)
                };
                assert_eq!(value(core), value(default), "{system}, {players}");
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
    let four = multitap_options_for(&NOSTYRA_PSX, "psx", 4);
    assert_eq!(four, [("nostyra_psx_multitap", "port 1")]);
}

/// Our PS1 core reads the sticks and shakes the pad; PCSX ReARMed stays as it was, and so
/// does what the web edition reads (`SystemSpec`).
#[test]
fn what_only_our_ps1_core_knows_stays_its_own() {
    let differs = |core: &&CoreSpec| {
        core.visible_save_file.is_some()
            || core.analog_sticks.is_some()
            || !core.extra_pad_actions.is_empty()
            || core.rumble
    };
    let found: Vec<_> = CORES.into_iter().filter(differs).collect();
    assert_eq!(
        ids(&found),
        [
            "nostyra_psx",
            "nostyra_n64",
            "nostyra_dreamcast",
            "nostyra_gamecube",
            "nostyra_ps2"
        ]
    );
    for core in [
        NOSTYRA_N64,
        NOSTYRA_DREAMCAST,
        NOSTYRA_GAMECUBE,
        NOSTYRA_PS2,
    ] {
        let without_motors = CoreSpec {
            rumble: false,
            visible_save_file: None,
            ..core
        };
        assert!(!differs(&&without_motors), "{}", core.id);
    }
    let (ours, theirs) = (&NOSTYRA_PSX, &PCSX_REARMED);
    assert_eq!(analog_sticks_for(&PSX, ours), AnalogSticks::Both);
    assert_eq!(analog_sticks_for(&PSX, theirs), AnalogSticks::None);
    assert_eq!(pad_actions_for(&PSX, theirs), PSX.pad_actions);
    let all = pad_actions_of_every_core(&PSX);
    assert_eq!(pad_actions_for(&PSX, ours), all);
    assert_eq!(all, PS2.pad_actions, "a DualShock like the PS2's");
    for system in ALL_SYSTEMS.into_iter().filter(|system| system.id != "psx") {
        assert_eq!(pad_actions_of_every_core(system), system.pad_actions);
    }
}

#[test]
fn wii_games_have_options_and_a_save_file_of_their_own() {
    let keys = |system| -> Vec<_> {
        let options = NOSTYRA_GAMECUBE.player_options_on(system).into_iter();
        options
            .map(|option| option.key.trim_start_matches("nostyra_gamecube_"))
            .collect()
    };
    assert_eq!(keys("gc"), ["resolution"]);
    assert_eq!(keys("wii"), ["resolution", "wii_controls", "wii_picture"]);
    let file = |system| NOSTYRA_GAMECUBE.visible_save_file_on(system);
    assert_eq!(file("gc"), Some("gamecube-card-a.raw"));
    assert_eq!(file("wii"), Some("wii-saves.bin"));
    assert_eq!(
        NOSTYRA_PS2.visible_save_file_on("ps2"),
        Some("ps2-card-1.ps2")
    );
    assert_eq!(DOLPHIN.visible_save_file_on("wii"), None);
}

/// Both PS1 cores keep the same two cards; ours also lets the host look at the second.
#[test]
fn ps1_cores_share_their_memory_cards() {
    assert_eq!(NOSTYRA_PSX.memory_cards, PCSX_REARMED.memory_cards);
    let second = NOSTYRA_PSX.visible_save_file.expect("second card");
    let slot = MemoryCardSlot::CoreFile(second);
    assert_eq!(NOSTYRA_PSX.memory_cards, [MemoryCardSlot::SaveRam, slot]);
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
        ("psx", ["pcsx-rearmed", "nostyra_psx"]),
        ("nds", ["melonds_ds", "nostyra_nds"]),
        ("n64", ["mupen64plus-next", "nostyra_n64"]),
        ("dreamcast", ["flycast", "nostyra_dreamcast"]),
        ("psp", ["ppsspp", "nostyra_psp"]),
        ("gc", ["dolphin-emu", "nostyra_gamecube"]),
        ("wii", ["dolphin-emu", "nostyra_gamecube"]),
        ("ps2", ["pcee2", "nostyra_ps2"]),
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
