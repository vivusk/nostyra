//! In-game saves between the two cores of each system (the downloaded one and ours),
//! both ways, on one save folder and through the runner's own steps: backup before the
//! load, `GameSaveData`, flush, unload. The test ROMs count their boots in battery RAM,
//! so a counter that goes on shows that the game itself sees the other core's save.
//! Pairs whose downloaded core is missing are skipped with a note.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use libretro_host::{CoreSession, NullAudioSink, NullVideoSink};
use system_catalog::{SystemSpec, GB, GBA, GBC, GENESIS, GG, NES, NINTENDO_64, SG1000, SMS, SNES};

use crate::core_switch_save_backup::back_up;
use crate::game_save_data::GameSaveData;
use crate::real_core_session_loader::how_to_get;
use crate::runner_core_options;
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{core_path, load_session_with, repo, scratch, CORE_LOCK};

mod game_boy_clock_tests;
mod late_length_tests;
mod lynx_eeprom_tests;
mod memory_stick_tests;
mod nes_eeprom_tests;
mod playstation_cards_tests;
mod snes_clock_tests;

/// One game on one save folder.
struct Game<'a> {
    system: &'static SystemSpec,
    rom: PathBuf,
    data: &'a Path,
}

impl Game<'_> {
    fn paths(&self, core_id: &str) -> RunnerDataPaths {
        let core = system_catalog::core(core_id).unwrap();
        let game = (self.system, core);
        RunnerDataPaths::resolve(Some(self.data), &self.rom, game, Some("ab12")).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths(self.system.standard_core_id)
            .saves_dir
            .join(name)
    }

    /// A session as the runner runs it; `play` starts right after the save is loaded.
    fn play<R>(&self, core_id: &str, play: impl FnOnce(&mut CoreSession) -> R) -> R {
        let paths = self.paths(core_id);
        back_up(&paths);
        // Drawn without a graphics card, whatever the machine; other cores ignore the key.
        let software = ("mupen64plus-rdp-plugin".to_owned(), "angrylion".to_owned());
        let options = runner_core_options::resolve(paths.core, &[software]);
        let mut session = load_session_with(core_id, &self.rom, &paths.saves_dir, &options);
        let mut saves = GameSaveData::load(&paths, &mut session, 0);
        let result = play(&mut session);
        saves.flush(&mut session);
        result
    }

    /// Names of the backups in the save folder, sorted.
    fn backups(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.file("").as_path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.contains(".before-import-"))
            .collect();
        names.sort();
        names
    }
}

fn run(session: &mut CoreSession, held: HeldInput, frames: u32) {
    let (mut video, mut audio, mut input) =
        (NullVideoSink::default(), NullAudioSink::default(), held);
    for _ in 0..frames {
        session
            .run_frame(&mut video, &mut audio, &mut input)
            .unwrap();
    }
}

/// Whether both cores are there; ours always is once cargo built it.
fn available(cores: [&str; 2]) -> bool {
    for core in cores {
        if !core_path(core).exists() {
            eprintln!("skipped {cores:?}: {}", how_to_get(core));
            return false;
        }
    }
    true
}

fn test_rom(extension: &str) -> PathBuf {
    repo(&format!("test-assets/roms/nostyra-test.{extension}"))
}

/// A save of `len` bytes as an earlier session left it: boot counter 1, the marker and
/// recognisable data to the end. The Nintendo 64 program writes 8 bytes at once.
fn earlier_save(len: usize) -> Vec<u8> {
    let mut save: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    save[..8].copy_from_slice(&[1, 0xA5, 0, 0, 0, 0, 0, 0]);
    save
}

/// first → second → first: each session loads what the one before wrote, its game
/// counts one boot more, and nothing else in the file changes.
fn check_exchange(system: &'static SystemSpec, extension: &str, len: usize, cores: [&str; 2]) {
    let [first, second] = cores;
    let data = scratch(&format!("exchange-{first}-{extension}"));
    let game = Game {
        system,
        rom: test_rom(extension),
        data: data.path(),
    };
    let label = format!("{first} -> {second} ({extension})");
    let srm = game.file("save.srm");
    let mut expected = earlier_save(len);
    fs::write(&srm, &expected).unwrap();
    for core in [first, second, first] {
        let loaded = game.play(core, |session| {
            let loaded = session.save_ram_mut().unwrap().to_vec();
            run(session, HeldInput::None, 30);
            loaded
        });
        assert_eq!(loaded[..len], expected, "{label}: {core} loads the save");
        expected[0] += 1;
        let saved = fs::read(&srm).unwrap();
        assert_eq!(saved.len(), len, "{label}: size kept by {core}");
        assert!(saved == expected, "{label}: contents kept by {core}");
    }
    let mut backups = cores.map(|core| format!("save.srm.before-import-{core}"));
    backups.sort();
    let made = game.backups();
    let made: Vec<_> = made.iter().filter(|n| n.starts_with("save.srm")).collect();
    assert_eq!(made, backups.iter().collect::<Vec<_>>(), "{label}");
    assert!(!game.file("save.srm.bak").exists(), "{label}: same size");
}

#[test]
fn cross_core_save_exchange_battery_ram_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let games: [(&'static SystemSpec, &str, usize, [&str; 2]); 9] = [
        (&SNES, "sfc", 2048, ["snes9x", "nostyra_snes"]),
        (&NES, "nes", 8192, ["mesen", "nostyra_nes"]),
        (&GB, "gb", 8192, ["mgba", "nostyra_gb"]),
        (&GBC, "gbc", 8192, ["mgba", "nostyra_gb"]),
        (&GBA, "gba", 32 * 1024, ["mgba", "nostyra_gba"]),
        // Both cut the file after the last byte that is not 0xFF.
        (&GENESIS, "gen", 1024, ["genesis_plus_gx", "nostyra_sega"]),
        (&SMS, "sms", 1024, ["genesis_plus_gx", "nostyra_sega"]),
        (&GG, "gg", 1024, ["genesis_plus_gx", "nostyra_sega"]),
        // EEPROM, four Controller Paks, SRAM and Flash in one file.
        (
            &NINTENDO_64,
            "z64",
            296_960,
            ["mupen64plus-next", "nostyra_n64"],
        ),
    ];
    for (system, extension, len, [old, own]) in games {
        if available([old, own]) {
            check_exchange(system, extension, len, [old, own]);
            check_exchange(system, extension, len, [own, old]);
        }
    }
}

/// The SG-1000 test ROM has no battery RAM: neither core leaves a save behind.
#[test]
fn cross_core_save_exchange_without_battery_ram() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let cores = ["genesis_plus_gx", "nostyra_sega"];
    if !available(cores) {
        return;
    }
    let data = scratch("exchange-sg");
    let game = Game {
        system: &SG1000,
        rom: test_rom("sg"),
        data: data.path(),
    };
    for core in cores {
        game.play(core, |session| run(session, HeldInput::None, 30));
        assert!(!game.file("save.srm").exists(), "{core}");
    }
    assert_eq!(game.backups(), ["no-save.before-import-nostyra_sega"]);
}

/// A file longer than the core's memory (Genesis Plus GX before it cut its files): the
/// new core takes the start and keeps the whole file as `save.srm.bak`.
#[test]
fn cross_core_save_exchange_of_a_file_longer_than_the_memory() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let own = "nostyra_sega";
    if !available(["genesis_plus_gx", own]) {
        return;
    }
    let data = scratch("exchange-long");
    let game = Game {
        system: &GENESIS,
        rom: test_rom("gen"),
        data: data.path(),
    };
    let srm = game.file("save.srm");
    let mut save = earlier_save(1024);
    save.resize(128 * 1024, 0xFF);
    fs::write(&srm, &save).unwrap();
    game.play(own, |session| {
        assert!(session.save_ram_mut().unwrap().len() < save.len());
        assert!(!game.file("save.srm.bak").exists(), "not at the load");
        run(session, HeldInput::None, 30);
    });
    assert_eq!(fs::read(game.file("save.srm.bak")).unwrap(), save);
    let mut expected = earlier_save(1024);
    expected[0] = 2;
    assert!(fs::read(&srm).unwrap() == expected, "cut, nothing lost");
    game.play("genesis_plus_gx", |session| {
        run(session, HeldInput::None, 30);
    });
    expected[0] = 3;
    assert!(fs::read(&srm).unwrap() == expected);
}
