//! Netplay guests and spectators play on the host's memory cards: theirs stay as they are.

use super::*;

#[test]
fn a_guests_second_card_stays_after_the_hosts_state_was_loaded() {
    let Some(_lock) = core_for_test() else { return };
    let host = Game::that_saves();
    let mut playing = host.start(true);
    playing.save_in_game();
    let state = playing.session.serialize().unwrap();
    playing.quit();
    assert_eq!(host.saved_numbers(), [1, 1], "the host's saves are written");

    let guest = Game::that_saves();
    let own: Vec<u8> = (0..128 * 1024).map(|i| (i % 251) as u8).collect();
    for name in ["save.srm", CARD_2] {
        std::fs::write(guest.file(name), &own).unwrap();
    }
    let mut playing = guest.start(false);
    let own_card = playing.session.save_file().unwrap().to_vec();
    assert!(own_card != own, "not even read");
    playing.session.unserialize(&state).unwrap();
    assert_eq!(playing.numbers(), [1, 1], "plays on the host's");
    playing.save_in_game();
    assert_eq!(playing.numbers(), [2, 2]);
    playing.run(HeldInput::None, 150); // by now the core has written its file
    playing.quit();
    for name in ["save.srm", CARD_2] {
        assert!(std::fs::read(guest.file(name)).unwrap() == own, "{name}");
    }
}
