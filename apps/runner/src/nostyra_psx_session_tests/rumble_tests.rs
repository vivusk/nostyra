//! The way of a motor command from the game through the core to the host.

use super::*;

#[test]
fn a_motor_turns_as_long_as_the_game_wants() {
    let Some(_lock) = core_for_test() else { return };
    let mut playing = Game::that_saves().start(true);
    let small_motor = [0, u16::MAX];
    for (held, expected) in [
        (HeldInput::None, [0; 2]),
        (HeldInput::B, small_motor),
        (HeldInput::None, [0; 2]),
    ] {
        playing.run(held, 60);
        assert_eq!(playing.session.rumble(0), expected, "{held:?}");
        assert_eq!(playing.session.rumble(1), [0; 2], "nobody else's");
    }
}
