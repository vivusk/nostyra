//! Folder layout, names and the clean-up of stale browser files.

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal
use super::*;

const SHA1: &str = "6b47bb75d16514b6a476aa0c73a683a2a4c18765";

#[test]
fn resolve_creates_layout_under_override() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-")
        .tempdir()
        .unwrap();
    let root = temp.path();
    let paths = RunnerDataPaths::resolve(
        Some(root),
        Path::new("Game.nes"),
        (&system_catalog::NES, &system_catalog::MESEN),
        Some(SHA1),
    )
    .unwrap();
    assert!(paths.states_dir.is_dir() && paths.saves_dir.is_dir());
    let game_dir = root.join("saves").join("nes").join("Game [6B47BB75]");
    assert_eq!(paths.sram_file, game_dir.join(ipc_protocol::SRAM_FILE_NAME));
    assert_eq!(paths.rtc_file, game_dir.join(ipc_protocol::RTC_FILE_NAME));
    assert_eq!(paths.states_dir, game_dir);
    assert_eq!(paths.data_root, root);
}

#[test]
fn opening_a_game_removes_stale_browser_swap_files_only() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-swap-")
        .tempdir()
        .unwrap();
    let game_dir = temp
        .path()
        .join("saves")
        .join("nes")
        .join("Game [6B47BB75]");
    std::fs::create_dir_all(&game_dir).unwrap();
    for name in ["save.srm.crswap", "web-slot1.state.crswap", "save.web.srm"] {
        std::fs::write(game_dir.join(name), b"x").unwrap();
    }
    let two_days_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    std::fs::File::options()
        .write(true)
        .open(game_dir.join("save.srm.crswap"))
        .and_then(|file| file.set_modified(two_days_ago))
        .unwrap();
    RunnerDataPaths::resolve(
        Some(temp.path()),
        Path::new("Game.nes"),
        (&system_catalog::NES, &system_catalog::MESEN),
        Some(SHA1),
    )
    .unwrap();
    assert!(!game_dir.join("save.srm.crswap").exists(), "stale: removed");
    assert!(
        game_dir.join("web-slot1.state.crswap").exists(),
        "fresh: may be in use"
    );
    assert!(game_dir.join("save.web.srm").exists());
}

#[test]
fn folder_and_title_use_the_shared_rom_key() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-key-")
        .tempdir()
        .unwrap();
    let root = temp.path();
    let paths = RunnerDataPaths::resolve(
        Some(root),
        Path::new("roms/CON.sfc"),
        (&system_catalog::SNES, &system_catalog::SNES9X),
        Some(SHA1),
    )
    .unwrap();
    assert_eq!(paths.rom_name, "CON_");
    assert_eq!(
        paths.saves_dir,
        root.join("saves").join("snes").join("CON_ [6B47BB75]")
    );
}

#[test]
fn without_a_sha1_the_rom_is_hashed() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-hash-")
        .tempdir()
        .unwrap();
    let rom = temp.path().join("Game.sfc");
    std::fs::write(&rom, [0u8; 1024]).unwrap();
    let paths = RunnerDataPaths::resolve(
        Some(temp.path()),
        &rom,
        (&system_catalog::SNES, &system_catalog::SNES9X),
        None,
    )
    .unwrap();
    // sha1 of 1 KiB of zeros.
    assert_eq!(
        paths.content_sha1,
        "60CACBF3D72E1E7834203DA608037B1BF83B40E8"
    );
    assert!(paths.saves_dir.ends_with("Game [60CACBF3]"));
}

#[test]
fn the_loaded_cores_spec_names_the_save_files() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-core-")
        .tempdir()
        .unwrap();
    let resolve = |rom: &str, game| {
        RunnerDataPaths::resolve(Some(temp.path()), Path::new(rom), game, Some(SHA1)).unwrap()
    };
    let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    let lynx = resolve(
        "Game.lnx",
        (&system_catalog::LYNX, &system_catalog::NOSTYRA_LYNX),
    );
    assert_eq!(name(&lynx.sram_file), "content.eeprom");
    assert_eq!(name(&lynx.rtc_file), "rtc.bin");
    let snes = resolve(
        "Game.sfc",
        (&system_catalog::SNES, &system_catalog::NOSTYRA_SNES),
    );
    assert_eq!(name(&snes.sram_file), "save.srm");
    assert_eq!(name(&snes.rtc_file), "rtc.nostyra.bin");
}

#[test]
fn the_content_stem_is_that_of_the_file_the_core_gets() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-paths-stem-")
        .tempdir()
        .unwrap();
    let game = (&system_catalog::NES, &system_catalog::NOSTYRA_NES);
    let rom = Path::new("roms/My: Game v1.1.zip");
    let paths = RunnerDataPaths::resolve(Some(temp.path()), rom, game, Some(SHA1)).unwrap();
    assert_eq!(paths.content_stem, "My: Game v1.1");
    let paths = paths.with_content(Path::new("staging/1/content.nes"), None);
    assert_eq!(paths.content_stem, "content");
}
