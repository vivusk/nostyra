//! The Lynx cartridge EEPROM: Handy reads and writes `content.eeprom` by itself, our
//! core gets the same file from the runner.

use system_catalog::LYNX;

use super::*;

const EEPROM_BYTES: usize = 128;

/// As the runner loads the game: `load_session` has no staging folder, so the ROM
/// itself is called `content` here.
fn game(data: &Path) -> Game<'_> {
    let rom = data.join("content.lnx");
    fs::copy(test_rom("lnx"), &rom).unwrap();
    Game {
        system: &LYNX,
        rom,
        data,
    }
}

#[test]
fn cross_core_save_exchange_lynx_eeprom_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let (old, own) = ("handy", "nostyra_lynx");
    if !available([old, own]) {
        return;
    }
    let data = scratch("exchange-lynx");
    let game = game(data.path());
    let eeprom = game.file("content.eeprom");
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);

    // Handy starts the game; ours goes on with its file and changes it.
    game.play(old, |session| run(session, HeldInput::None, 30));
    let blank = fs::read(&eeprom).unwrap();
    assert_eq!(blank.len(), EEPROM_BYTES);
    let progress = earlier_save(EEPROM_BYTES);
    game.play(own, |session| {
        assert_eq!(session.save_ram_mut().unwrap(), blank);
        run(session, HeldInput::None, 30);
        session.save_ram_mut().unwrap().copy_from_slice(&progress);
    });
    assert_eq!(fs::read(&eeprom).unwrap(), progress);
    assert!(!game.file("save.srm").exists(), "one file for both cores");

    // Handy loads it: it writes its own memory to the file when it closes.
    let file = fs::File::options().write(true).open(&eeprom).unwrap();
    file.set_modified(long_ago).unwrap();
    drop(file);
    game.play(old, |session| run(session, HeldInput::None, 30));
    let written = fs::metadata(&eeprom).unwrap().modified().unwrap();
    assert!(written > long_ago, "Handy wrote the file");
    assert_eq!(fs::read(&eeprom).unwrap(), progress);

    // And back to ours.
    game.play(own, |session| {
        assert_eq!(session.save_ram_mut().unwrap(), progress);
    });
    let backups = [old, own].map(|core| format!("content.eeprom.before-import-{core}"));
    assert_eq!(game.backups(), backups);
}
