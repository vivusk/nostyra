//! NES cartridges with an EEPROM (Bandai, mapper 16): Mesen keeps it in a file of its
//! own, `<content>.eeprom256`, our core in battery RAM, which the runner writes to both
//! files. The ROM copies the EEPROM to work RAM at boot and counts button presses in it
//! (`build-nostyra-test-nes-eeprom-rom.py`).

use ipc_protocol::{state_file_for, StateSidecar, StateSlotId, SIDECAR_FILE_EXT};
use video_renderer::RgbaFrameBuffer;

use super::*;
use crate::runner_real_core_suite::load_session;

const SIZE: usize = 256;
/// Work RAM: the copy of the EEPROM and the sign that it is complete.
const COPY: usize = 0x0300;
const COPIED: (usize, u8) = (0x0010, 0x5A);

/// The EEPROM as the game sees it.
fn seen_by_game(session: &mut CoreSession) -> Vec<u8> {
    let ram = session.system_ram().unwrap();
    assert_eq!(ram[COPIED.0], COPIED.1, "EEPROM read");
    ram[COPY..COPY + SIZE].to_vec()
}

fn press_button(session: &mut CoreSession) {
    run(session, HeldInput::B, 60);
    run(session, HeldInput::None, 60);
}

fn game(data: &Path) -> Game<'_> {
    Game {
        system: &NES,
        rom: repo("test-assets/roms/nostyra-test-eeprom.nes"),
        data,
    }
}

/// Mesen's own file goes to our core and back, with progress on each side.
#[test]
fn cross_core_save_exchange_nes_eeprom_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let (old, own) = ("mesen", "nostyra_nes");
    if !available([old, own]) {
        return;
    }
    let data = scratch("exchange-nes-eeprom");
    let game = game(data.path());
    let mirror = game.file("nostyra-test-eeprom.eeprom256");
    let mut expected = earlier_save(SIZE);
    fs::write(&mirror, &expected).unwrap();
    for core in [own, old, own, old] {
        game.play(core, |session| {
            run(session, HeldInput::None, 120);
            assert_eq!(seen_by_game(session), expected, "{core} reads the save");
            press_button(session);
            expected[0] += 1;
            assert_eq!(seen_by_game(session), expected, "{core} counts");
        });
        assert_eq!(fs::read(&mirror).unwrap(), expected, "{core} saves");
        if core == own {
            assert_eq!(fs::read(game.file("save.srm")).unwrap(), expected);
        }
    }
}

/// Mapper 159 has 128 bytes in `<content>.eeprom128`. Its chip speaks another protocol
/// than the ROM, which would garble it: only the files are compared, and Mesen closes
/// the game before its first frame.
#[test]
fn cross_core_save_exchange_nes_eeprom_of_128_bytes() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let (old, own) = ("mesen", "nostyra_nes");
    if !available([old, own]) {
        return;
    }
    let data = scratch("exchange-nes-eeprom-128");
    let mut game = game(data.path());
    let mut rom = fs::read(&game.rom).unwrap();
    (rom[6], rom[7]) = (0xF2, 0x90);
    rom[8..16].fill(0);
    game.rom = data.path().join("Some Game.nes");
    fs::write(&game.rom, rom).unwrap();
    let mirror = game.file("Some Game.eeprom128");
    game.play(old, |session| run(session, HeldInput::None, 30));
    assert_eq!(
        fs::read(&mirror).unwrap().len(),
        128,
        "Mesen's name and size"
    );
    let save = earlier_save(128);
    fs::write(&mirror, &save).unwrap();
    game.play(own, |session| {
        assert_eq!(session.save_ram_mut().unwrap(), save);
        session.save_ram_mut().unwrap()[0] = 9;
    });
    let saved = fs::read(&mirror).unwrap();
    assert_eq!((saved[0], &saved[1..]), (9, &save[1..]));
    assert_eq!(fs::read(game.file("save.srm")).unwrap(), saved);
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = fs::File::options().write(true).open(&mirror).unwrap();
    file.set_modified(long_ago).unwrap();
    drop(file);
    game.play(old, |_| ());
    let written = fs::metadata(&mirror).unwrap().modified().unwrap();
    assert!(written > long_ago, "Mesen wrote the file");
    assert_eq!(fs::read(&mirror).unwrap(), saved, "from what it loaded");
}

/// 256 bytes of battery RAM without an EEPROM (Taito X1-005, mapper 207): both cores
/// use `save.srm`, and no mirror appears that only ours would keep up to date.
#[test]
fn cross_core_save_exchange_nes_chip_ram_has_no_mirror() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let (old, own) = ("mesen", "nostyra_nes");
    if !available([old, own]) {
        return;
    }
    let data = scratch("exchange-nes-chip-ram");
    let mut game = game(data.path());
    let mut rom = fs::read(&game.rom).unwrap();
    (rom[6], rom[7]) = (0xF2, 0xC0);
    rom[8..16].fill(0);
    game.rom = data.path().join("Some Game.nes");
    fs::write(&game.rom, rom).unwrap();
    let mut save = earlier_save(SIZE);
    fs::write(game.file("save.srm"), &save).unwrap();
    for core in [own, old, own] {
        game.play(core, |session| {
            let ram = session.save_ram_mut().unwrap();
            assert_eq!(ram, save, "{core}");
            ram[0] += 1;
        });
        save[0] += 1;
        assert_eq!(fs::read(game.file("save.srm")).unwrap(), save, "{core}");
    }
    let mirror = game.file("Some Game.eeprom256");
    assert!(!mirror.exists());
}

/// With an old header Mesen reports 8 KiB of battery RAM. It loads our 256 bytes into
/// their start and leaves the file alone: its states name the file's CRC, or Continue
/// would warn of a newer in-game save every time.
#[test]
fn cross_core_save_exchange_nes_states_name_the_shorter_save_file() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mesen = "mesen";
    if !available([mesen, "nostyra_nes"]) {
        return;
    }
    let data = scratch("exchange-nes-short-file");
    let mut game = game(data.path());
    let mut rom = fs::read(&game.rom).unwrap();
    rom[7] &= 0xF0;
    rom[8..16].fill(0);
    game.rom = data.path().join("Some Game.nes");
    fs::write(&game.rom, rom).unwrap();
    let srm = game.file("save.srm");
    let short = earlier_save(SIZE);
    fs::write(&srm, &short).unwrap();

    let paths = game.paths(mesen);
    let mut session = load_session(mesen, &game.rom, &paths.saves_dir);
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    let recorded = |saves: &GameSaveData, session: &mut CoreSession| {
        let auto = StateSlotId::Auto;
        let frame = RgbaFrameBuffer::default();
        saves.save_slot(session, auto, &frame, None).unwrap();
        saves.wait_background_writes();
        let prefix = paths.core.state_stem_prefix;
        let sidecar = state_file_for(&paths.states_dir, prefix, auto, SIDECAR_FILE_EXT);
        let sidecar: StateSidecar = serde_json::from_slice(&fs::read(sidecar).unwrap()).unwrap();
        sidecar.sram_crc32.unwrap()
    };
    let on_disk = || crc32fast::hash(&fs::read(&srm).unwrap());
    run(&mut session, HeldInput::None, 30);
    assert!(session.save_ram_mut().unwrap().len() > SIZE);
    assert_eq!(recorded(&saves, &mut session), on_disk());
    saves.flush(&mut session);
    assert_eq!(fs::read(&srm).unwrap(), short, "nothing to write");
    assert_eq!(recorded(&saves, &mut session), on_disk());

    // New progress: the state names what the next flush writes, as for any game.
    session.save_ram_mut().unwrap()[0] = 7;
    let changed = recorded(&saves, &mut session);
    assert_ne!(changed, on_disk());
    saves.flush(&mut session);
    assert_eq!(changed, on_disk());
    // Back to the first contents: the file has the full length now.
    session.save_ram_mut().unwrap()[0] = short[0];
    saves.flush(&mut session);
    assert!(fs::read(&srm).unwrap().len() > SIZE);
    assert_eq!(recorded(&saves, &mut session), on_disk());
}

/// What Mesen writes for such a cartridge, with an NES 2.0 header and with an old one
/// (open questions of the save design); run with `--nocapture` to see it.
#[test]
fn cross_core_save_exchange_nes_eeprom_files_of_mesen() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available(["mesen", "nostyra_nes"]) {
        return;
    }
    let nes20 = fs::read(repo("test-assets/roms/nostyra-test-eeprom.nes")).unwrap();
    let mut ines = nes20.clone();
    ines[7] &= 0xF0;
    ines[8..16].fill(0);
    for (header, rom) in [("NES 2.0", nes20), ("iNES", ines)] {
        let data = scratch("mesen-eeprom-files");
        let mut game = game(data.path());
        game.rom = data.path().join("Some Game.nes");
        fs::write(&game.rom, rom).unwrap();
        let files = |step: &str| {
            let mut list = Vec::new();
            for entry in fs::read_dir(game.file("")).unwrap() {
                let path = entry.unwrap().path();
                let bytes = fs::read(&path).unwrap();
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                let blank = bytes.iter().all(|&byte| byte == 0);
                eprintln!(
                    "{header}, {step}: {:?} {} bytes, zeros: {blank}, starts {:02x?}, {modified:?}",
                    path.file_name().unwrap(),
                    bytes.len(),
                    &bytes[..bytes.len().min(4)]
                );
                list.push((path, bytes, modified));
            }
            list.sort();
            list
        };
        game.play("mesen", |session| {
            let ram = session.save_ram_mut().map(|ram| ram.to_vec());
            eprintln!("{header}: SAVE_RAM {:?} bytes", ram.map(|ram| ram.len()));
            run(session, HeldInput::None, 120);
            files("while playing");
            press_button(session);
        });
        files("after a button");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        game.play("mesen", |session| run(session, HeldInput::None, 120));
        files("after a session without progress");
        // Whatever Mesen's `save.srm` holds, our core finds the progress.
        game.play("nostyra_nes", |session| {
            let ram = session.save_ram_mut().unwrap();
            eprintln!("{header}: our SAVE_RAM {} bytes", ram.len());
            assert_eq!(ram[..2], [1, 0xA5], "{header}");
        });
    }
}
