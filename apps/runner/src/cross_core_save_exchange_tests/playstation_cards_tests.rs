//! Both PlayStation memory cards: the runner keeps the first one in `save.srm`, both cores
//! read and write the second one by themselves. The program saves on both at every press of
//! Cross: it reads its number from each card and writes the next one.

use system_catalog::PSX;

use super::*;
use crate::nostyra_psx_session_tests::card_program::{card_program, PROGRESS};

const CARDS: [&str; 2] = ["save.srm", ipc_protocol::SECOND_CARD_FILE_NAME];

/// `cores` in turn; each goes on where the one before stopped, on both cards.
fn check_cards(cores: [&str; 3]) {
    let data = scratch("exchange-psx");
    let rom = data.path().join("saves.exe");
    fs::write(&rom, card_program()).unwrap();
    let game = Game {
        system: &PSX,
        rom,
        data: data.path(),
    };
    let mut before: Option<[Vec<u8>; 2]> = None;
    for (number, core) in (1..).zip(cores) {
        game.play(core, |session| {
            run(session, HeldInput::None, 60);
            run(session, HeldInput::B, 5);
            run(session, HeldInput::None, 60);
        });
        let cards = CARDS.map(|name| fs::read(game.file(name)).unwrap());
        for (i, card) in cards.iter().enumerate() {
            let what = format!("{cores:?}, session {number}: {}", CARDS[i]);
            assert_eq!(card.len(), 128 * 1024, "{what}");
            assert!(card[PROGRESS].iter().all(|&b| b == number), "{what}");
            // Nothing but the number has changed.
            if let Some(before) = &before {
                let mut expected = before[i].clone();
                expected[PROGRESS].fill(number);
                assert!(*card == expected, "{what}");
            }
        }
        before = Some(cards);
    }
    // One copy for each core that found another one's saves.
    let mut backups: Vec<_> = CARDS
        .iter()
        .flat_map(|card| [cores[0], cores[1]].map(|core| format!("{card}.before-import-{core}")))
        .collect();
    if cores[0] != PSX.standard_core_id {
        // Ours was the first one: there was nothing to copy, and that is noted.
        backups.push(format!("no-save.before-import-{}", cores[0]));
    }
    backups.sort();
    assert_eq!(game.backups(), backups, "{cores:?}");
}

#[test]
fn cross_core_save_exchange_memory_cards_both_ways() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let (old, own) = ("pcsx-rearmed", "nostyra_psx");
    if available([old, own]) {
        check_cards([old, own, old]);
        check_cards([own, old, own]);
    }
}
