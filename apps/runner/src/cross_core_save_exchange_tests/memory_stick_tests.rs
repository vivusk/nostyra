//! The PSP's memory stick, which both cores keep in the game's save folder. PPSSPP loads what
//! our core saves. It encrypts its own saves: ours can not load them, says so, and leaves every
//! byte of them alone, so that they are still there for PPSSPP.

use std::collections::BTreeMap;

use system_catalog::{NOSTYRA_PSP, PPSSPP, PSP};

use super::*;
use crate::core_system_assets::{cores_dir_of, ensure_core_assets};
use crate::nostyra_psp_session_tests::save_program::{
    bytes_of, loading_program, saving_program, SAVE,
};
use crate::psp_real_core_suite_tests::checks::boot;
use crate::real_core_session_loader::load_session_in;

const OURS: &[u8; 16] = b"SAVED BY NOSTYRA";
const THEIRS: &[u8; 16] = b"SAVED BY PPSSPP ";

/// What a session leaves in the program's memory, and what the core has told the player.
struct Played {
    bytes: [u8; 16],
    messages: Vec<String>,
}

/// One session of a program on the save folder that all programs share.
fn play(data: &Path, core_id: &str, program: &[u8]) -> Played {
    let rom = data.join("game.elf");
    fs::write(&rom, program).unwrap();
    let game = Game {
        system: &PSP,
        rom,
        data,
    };
    let paths = game.paths(core_id);
    back_up(&paths);
    ensure_core_assets(
        paths.core,
        &paths.system_dir,
        cores_dir_of(&core_path(core_id)),
    )
    .unwrap();
    // Drawn without a graphics card; our core ignores the key.
    let software = ("ppsspp_backend".to_owned(), "none".to_owned());
    let options = runner_core_options::resolve(paths.core, &[software]);
    let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
    let mut session = load_session_in(core_id, &game.rom, dirs, &options, None);
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    if core_id == PPSSPP.id {
        boot(&mut session, 0);
    }
    run(&mut session, HeldInput::None, 120);
    let played = Played {
        bytes: bytes_of(session.system_ram().unwrap()),
        messages: session.take_core_messages(),
    };
    saves.flush(&mut session);
    played
}

/// Every file of the save with its bytes.
fn save_files(data: &Path) -> BTreeMap<String, Vec<u8>> {
    let game = Game {
        system: &PSP,
        rom: data.join("game.elf"),
        data,
    };
    let entries = fs::read_dir(game.file(SAVE)).unwrap();
    entries
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, fs::read(entry.path()).unwrap())
        })
        .collect()
}

#[test]
fn cross_core_save_exchange_ppsspp_loads_our_memory_stick() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available([PPSSPP.id, NOSTYRA_PSP.id]) {
        return;
    }
    let data = scratch("exchange-psp-ours");
    play(data.path(), NOSTYRA_PSP.id, &saving_program(OURS));
    let before = save_files(data.path());
    assert_eq!(before["DATA.BIN"], OURS);
    let played = play(data.path(), PPSSPP.id, &loading_program());
    assert_eq!(played.bytes, *OURS, "PPSSPP loads it");
    assert_eq!(save_files(data.path()), before, "only read");
    let played = play(data.path(), NOSTYRA_PSP.id, &loading_program());
    assert_eq!(played.bytes, *OURS, "and so do we, afterwards");
    assert!(played.messages.is_empty(), "{:?}", played.messages);
}

#[test]
fn cross_core_save_exchange_our_core_leaves_encrypted_saves_alone() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available([PPSSPP.id, NOSTYRA_PSP.id]) {
        return;
    }
    let data = scratch("exchange-psp-theirs");
    play(data.path(), PPSSPP.id, &saving_program(THEIRS));
    let before = save_files(data.path());
    assert_eq!(before["DATA.BIN"].len(), 32);
    for program in [saving_program(OURS), loading_program()] {
        let played = play(data.path(), NOSTYRA_PSP.id, &program);
        let message = "This save is encrypted, so Nostyra can neither load it nor save over it.";
        assert_eq!(played.messages, [message]);
        assert_ne!(played.bytes, *THEIRS);
        assert_eq!(save_files(data.path()), before, "every byte stays");
    }
    let played = play(data.path(), PPSSPP.id, &loading_program());
    assert_eq!(played.bytes, *THEIRS, "still there for PPSSPP");
}
