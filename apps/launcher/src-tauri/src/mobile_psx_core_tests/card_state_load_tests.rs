//! Loaded states bring both memory cards back: what the files hold after the next flush, and
//! what Continue says about them.

use super::*;

/// Continue brings both cards back to the resume point, so the launcher warns as soon as
/// one of them is another one.
#[test]
fn mobile_psx_continue_warns_when_a_card_is_newer() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.save_in_game();
    playing.flush();
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    assert_eq!(phone.continue_warnings(), []);
    let older = CARDS.map(|name| fs::read(phone.saves.join(name)).unwrap());

    // The game saves again, goes to the background, and the system ends the app.
    playing.save_in_game();
    playing.flush();
    assert_eq!(phone.continue_warnings(), [ResumeWarning::SramNewer]);
    drop(playing);
    let newer = CARDS.map(|name| fs::read(phone.saves.join(name)).unwrap());
    for (card, content) in CARDS.iter().zip(&older) {
        fs::write(phone.saves.join(card), content).unwrap();
        let other = usize::from(*card == CARDS[0]);
        assert!(fs::read(phone.saves.join(CARDS[other])).unwrap() == newer[other]);
        assert_eq!(phone.continue_warnings(), [ResumeWarning::SramNewer]);
        fs::write(phone.saves.join(card), &newer[1 - other]).unwrap();
    }

    let mut playing = phone.start(&NOSTYRA_PSX);
    assert_eq!(playing.numbers(), [2; 2], "Start fresh has the newer ones");
    playing
        .slots
        .load(RESUME_POINT, &mut playing.session)
        .unwrap();
    assert_eq!(playing.numbers(), [1; 2]);
    playing.flush();
    assert_eq!(phone.saved_numbers(), [1; 2]);
    assert_eq!(phone.continue_warnings(), []);
}

/// Frames after which the core has written a changed card 2 by itself.
const CORE_HAS_WRITTEN: u32 = 150;

/// The core writes card 2 between two flushes, and a loaded state brings back what the last
/// flush wrote: the file is another one all the same.
#[test]
fn mobile_psx_flush_after_a_state_load_writes_the_cards_of_the_game() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.run(0, 30);
    playing.slots.save(0, &mut playing.session).unwrap();
    playing.save_in_game();
    playing.run(0, CORE_HAS_WRITTEN);
    playing.flush();
    playing.slots.save(1, &mut playing.session).unwrap();
    assert_eq!(phone.saved_numbers(), [1; 2]);

    // An older state and back: in between the core has written the older card.
    playing.slots.load(0, &mut playing.session).unwrap();
    playing.run(0, CORE_HAS_WRITTEN);
    assert_eq!(phone.saved_numbers(), [1, 0]);
    playing.slots.load(1, &mut playing.session).unwrap();
    playing.flush();
    assert_eq!(phone.saved_numbers(), [1; 2]);

    // A newer save that only the core has written, then back.
    playing.save_in_game();
    playing.run(0, CORE_HAS_WRITTEN);
    assert_eq!(phone.saved_numbers(), [1, 2]);
    playing.slots.load(1, &mut playing.session).unwrap();
    playing.flush();
    assert_eq!(phone.saved_numbers(), [1; 2]);
}

/// The next checkpoint first puts back what a failed one had kept: also a card 2 that the
/// core has replaced since.
#[test]
fn mobile_psx_flush_after_a_failed_one_writes_both_cards() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    for goes_back in [false, true] {
        for core_writes_first in [false, true] {
            let phone = Phone::new();
            let mut playing = phone.start(&NOSTYRA_PSX);
            playing.save_in_game();
            playing.flush();
            playing.slots.save(1, &mut playing.session).unwrap();

            playing.save_in_game();
            if core_writes_first {
                playing.run(0, CORE_HAS_WRITTEN);
            }
            // A folder where the temporary file belongs makes the write fail.
            let temporary = phone.saves.join(format!("{}.tmp", CARDS[0]));
            fs::create_dir(&temporary).unwrap();
            assert!(playing.try_flush().is_err());
            fs::remove_dir(&temporary).unwrap();
            playing.run(0, CORE_HAS_WRITTEN);

            if goes_back {
                playing.slots.load(1, &mut playing.session).unwrap();
            }
            playing.flush();
            let number = if goes_back { 1 } else { 2 };
            let case = format!("goes back {goes_back}, core first {core_writes_first}");
            assert_eq!(phone.saved_numbers(), [number; 2], "{case}");
            drop(playing);
            assert_eq!(phone.saved_numbers(), [number; 2], "{case}, at the end");
        }
    }
}

/// The core plays without a card 2 that it cannot read: nothing to compare the file with.
#[test]
fn mobile_psx_continue_does_not_warn_of_a_card_2_that_cannot_be_read() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let phone = Phone::new();
    fs::create_dir_all(&phone.saves).unwrap();
    fs::write(phone.saves.join(CARDS[1]), b"damaged").unwrap();
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.save_in_game();
    playing.flush();
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    assert_eq!(phone.continue_warnings(), []);
    playing.save_in_game();
    playing.flush();
    let newer = phone.continue_warnings();
    assert_eq!(newer, [ResumeWarning::SramNewer], "card 1 still counts");
}
