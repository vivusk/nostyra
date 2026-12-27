//! Data locations every app must agree on (desktop launcher, runner, web edition).
//! Pure path builders under a given data root; the OS default roots and the per-game
//! entry lookup on disk live in `native_data_roots` (feature `native`).
//!
//! Per-game layout (names from `game_folder_key`: `<rom key> [<content id>]`):
//! saves in `<data>/saves/<system>/<name>/`, game config layer in
//! `<data>/config/game/<system>/<name>.toml`.

use std::path::{Path, PathBuf};

/// Marker file shipped beside the exes in the portable zip: its presence makes the copy
/// keep everything (data, data-folder choice) in its own folder.
pub const PORTABLE_MARKER_FILE: &str = "portable.txt";
/// Data root folder name inside a portable copy.
pub const PORTABLE_DATA_DIR: &str = "data";
/// The desktop launcher's library database, `<data>/nostyra.db` (the web edition
/// keeps its own database in the browser and never opens this one).
pub const DATABASE_FILE_NAME: &str = "nostyra.db";

/// `<data>/sessions/pending/`: one JSON file per finished session, written by the
/// runner (`--ipc`) or the web edition, imported and removed by the launcher.
pub fn pending_sessions_dir(data_root: &Path) -> PathBuf {
    data_root.join("sessions").join("pending")
}

/// `<data>/config/`: root of the TOML config layers (global/system/core/game).
pub fn config_dir(data_root: &Path) -> PathBuf {
    data_root.join("config")
}

/// `<data>/saves/`: every game's save folder (the launcher serves thumbnails from it).
pub fn saves_root(data_root: &Path) -> PathBuf {
    data_root.join("saves")
}

/// `<data>/system/`: BIOS and other core system files (the core's
/// `GET_SYSTEM_DIRECTORY`; the launcher's Settings → BIOS adds files here).
pub fn system_dir(data_root: &Path) -> PathBuf {
    data_root.join("system")
}

/// `<data>/temp/staged-content/`: one `<pid>/` folder per running runner holding the
/// content file staged for a core that loads by path (soft-patched or long-path
/// cartridges); removed on exit, stale folders cleaned at the next runner start.
pub fn staged_content_dir(data_root: &Path) -> PathBuf {
    data_root.join("temp").join("staged-content")
}

/// Battery SRAM file in the game's folder: the runner reads/writes it, the launcher
/// compares its CRC with a resume point's `sram_crc32`.
pub const SRAM_FILE_NAME: &str = "save.srm";

/// Cartridge clock file beside the SRAM, for cores that keep the clock apart from it
/// (`RETRO_MEMORY_RTC`, e.g. mGBA's Game Boy MBC3 games); written by the runner only.
pub const RTC_FILE_NAME: &str = "rtc.bin";

/// Clock file of a core of ours whose clock the system's other cores cannot read
/// (`CoreSpec::rtc_file`, kept equal by a runner test).
pub const OWN_CLOCK_FILE_NAME: &str = "rtc.nostyra.bin";

/// Cartridge EEPROM file that Handy writes by itself and our Lynx core shares
/// (`CoreSpec::save_ram_file`, kept equal by a runner test).
pub const CONTENT_EEPROM_FILE_NAME: &str = "content.eeprom";

/// Second memory card of a PlayStation game: both cores read and write it by themselves
/// (`CoreSpec::memory_cards`, kept equal by a runner test).
pub const SECOND_CARD_FILE_NAME: &str = "pcsx-card2.mcd";

/// Memory card in slot A of our GameCube core, which reads and writes it by itself
/// (`CoreSpec::visible_save_file`, kept equal by a runner test). Dolphin has files of its own.
pub const OWN_GAMECUBE_CARD_FILE_NAME: &str = "gamecube-card-a.raw";

/// What a Wii game keeps in our core, which reads and writes the file by itself
/// (`CoreSpec::other_visible_save_file`, kept equal by a runner test).
pub const OWN_WII_SAVES_FILE_NAME: &str = "wii-saves.bin";

/// Memory card in slot 1 of our PS2 core, which reads and writes it by itself
/// (`CoreSpec::visible_save_file`, kept equal by a runner test). PCEE2 has one for all games.
pub const OWN_PS2_CARD_FILE_NAME: &str = "ps2-card-1.ps2";

/// Memory cards of a Dreamcast game in the four controllers. Both cores read and write them by
/// themselves and name them after the game (`<product>.A1.bin`; `CoreSpec::card_file_endings`,
/// kept equal by a runner test).
pub const CARD_FILE_ENDINGS: [&str; 4] = [".A1.bin", ".B1.bin", ".C1.bin", ".D1.bin"];

/// Whether this is the name of such a card, and nothing but a name.
pub fn is_card_file_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && CARD_FILE_ENDINGS.iter().any(|end| name.ends_with(end))
}

/// `<data>/saves/<system>/`: the save folders of one system.
pub fn saves_system_dir(data_root: &Path, system: &str) -> PathBuf {
    saves_root(data_root).join(system)
}

/// `<data>/config/game/<system>/`: the game config layers of one system.
pub fn game_config_system_dir(data_root: &Path, system: &str) -> PathBuf {
    config_dir(data_root).join("game").join(system)
}

/// Extension of a game config layer file.
pub const GAME_CONFIG_EXT: &str = ".toml";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_file_names() {
        for name in ["NSTY-00001.A1.bin", "T1401N.D1.bin", "a b.C1.bin"] {
            assert!(is_card_file_name(name), "{name}");
        }
        for name in [
            ".A1.bin",
            "../x.A1.bin",
            "a\\x.A1.bin",
            "C:x.A1.bin",
            "x.A2.bin",
            "x.E1.bin",
            "x.A1.bin.before-import-flycast",
            "rtc.bin",
        ] {
            assert!(!is_card_file_name(name), "{name}");
        }
    }

    #[test]
    fn layout_under_the_data_root() {
        let root = Path::new("data");
        assert_eq!(
            saves_system_dir(root, "nes"),
            root.join("saves").join("nes")
        );
        assert_eq!(
            game_config_system_dir(root, "nes"),
            root.join("config").join("game").join("nes")
        );
        assert_eq!(system_dir(root), root.join("system"));
        assert_eq!(
            staged_content_dir(root),
            root.join("temp").join("staged-content")
        );
        assert_eq!(
            pending_sessions_dir(root),
            root.join("sessions").join("pending")
        );
    }
}
