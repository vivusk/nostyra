//! The save of a Nintendo DS game has the length of the chip on its card, which our core only
//! knows once the game has written. The test ROM writes a boot counter to an EEPROM of 8 KiB.

use system_catalog::NDS;

use super::*;
use crate::core_save_dir::CoreSaveDir;

const LENGTH: usize = 8 * 1024;
const OWN: &str = "nostyra_nds";

fn game(data: &Path) -> Game<'_> {
    Game {
        system: &NDS,
        rom: repo("test-assets/roms/nostyra-test-save.nds"),
        data,
    }
}

#[test]
fn cross_core_save_exchange_nintendo_ds_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let cores = [NDS.standard_core_id, OWN];
    if !available(cores) {
        return;
    }
    for [first, second] in [cores, [OWN, NDS.standard_core_id]] {
        let data = scratch(&format!("exchange-{first}-nds"));
        let game = game(data.path());
        let srm = game.file("save.srm");
        let mut rest = None;
        for (boots, core) in (1..).zip([first, second, first]) {
            game.play(core, |session| run(session, HeldInput::None, 60));
            let saved = fs::read(&srm).unwrap();
            assert_eq!((saved.len(), saved[0]), (LENGTH, boots), "{core}");
            // An unused chip is empty in our core, and holds zeros in melonDS.
            let rest = rest.get_or_insert(saved[2]);
            assert!(saved[2..].iter().all(|byte| byte == rest), "{core}");
        }
        let backups = game.backups();
        let copy = format!("save.srm.before-import-{second}");
        assert!(backups.contains(&copy), "{backups:?}");
    }
}

/// A state from before the game wrote makes the memory count as unknown again: the file keeps
/// its length, and a resume point the mark of that file.
#[test]
fn a_state_from_before_the_first_write_keeps_the_length() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !available([OWN, OWN]) {
        return;
    }
    let data = scratch("late-length");
    let game = game(data.path());
    let srm = game.file("save.srm");
    let mut earlier = vec![0xFF; LENGTH];
    earlier[..2].copy_from_slice(&[7, 0xA5]);
    fs::write(&srm, &earlier).unwrap();

    let paths = game.paths(OWN);
    let save_dir = CoreSaveDir::new(true, &paths.saves_dir).unwrap();
    let mut session = load_session_with(OWN, &game.rom, save_dir.path(), &[]);
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    let state = session.serialize().unwrap();
    let whole = session.save_ram_mut().unwrap().len();
    assert_eq!(whole, 1 << 20, "not known yet");
    saves.flush(&mut session);
    assert_eq!(fs::read(&srm).unwrap(), earlier, "nothing has changed");

    run(&mut session, HeldInput::None, 60);
    saves.flush(&mut session);
    let written = fs::read(&srm).unwrap();
    assert_eq!((written.len(), written[0]), (LENGTH, 8));

    session.unserialize(&state).unwrap();
    assert_eq!(session.save_ram_mut().unwrap().len(), whole);
    let picture = video_renderer::RgbaFrameBuffer::default();
    let auto = ipc_protocol::StateSlotId::Auto;
    saves.save_slot(&mut session, auto, &picture, None).unwrap();
    saves.flush(&mut session);
    assert!(
        fs::read(&srm).unwrap() == earlier,
        "back, as long as before"
    );
    let sidecar = fs::read(game.file("nostyra-auto.json")).unwrap();
    let sidecar: ipc_protocol::StateSidecar = serde_json::from_slice(&sidecar).unwrap();
    assert_eq!(sidecar.sram_crc32, Some(crc32fast::hash(&earlier)));
}
