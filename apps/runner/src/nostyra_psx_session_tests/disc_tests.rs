//! Disc changes, states across them, states of another game, and no BIOS file.

use ipc_protocol::StateSlotId;
use libretro_host::NullInputSource;
use video_renderer::RgbaFrameBuffer;

use super::*;
use crate::psx_real_core_suite_tests::{
    check_disk_control, check_l2_changes_the_frame, check_reset_restarts_the_disc,
};

/// The same checks as on PCSX ReARMed: L2, reset, and the two discs of the `.m3u` with
/// states of each loaded while the other is in.
#[test]
fn plays_the_test_discs_like_pcsx_rearmed() {
    let Some(_lock) = core_for_test() else { return };
    let mut playing = Game::test_disc("cue").start(true);
    playing.run(HeldInput::None, 30);
    check_l2_changes_the_frame(&mut playing.session);
    check_reset_restarts_the_disc(&mut playing.session);
    drop(playing);
    let labels = ["nostyra-test-psx (1)", "nostyra-test-psx (2)"];
    check_disk_control(&mut Game::test_disc("m3u").start(true).session, labels);
}

/// Neither a message nor a black picture without a BIOS file.
#[test]
fn starts_without_any_bios_file() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::test_disc("cue");
    let mut playing = game.start(true);
    assert_eq!(
        std::fs::read_dir(game.paths().system_dir).unwrap().count(),
        0
    );
    let mut frame = RgbaFrameBuffer::default();
    for _ in 0..120 {
        playing
            .session
            .run_frame(
                &mut frame,
                &mut NullAudioSink::default(),
                &mut NullInputSource,
            )
            .unwrap();
    }
    let messages: Vec<String> = playing.session.take_core_messages().into_iter().collect();
    assert_eq!(messages, [""; 0]);
    assert!(frame_has_a_picture(&frame));
}

fn frame_has_a_picture(frame: &RgbaFrameBuffer) -> bool {
    frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[..3] != [0; 3])
}

/// A state of another game that got under this game's name: the game goes on as if nothing
/// had happened, and the core says why, which the loop shows on screen.
#[test]
fn a_state_of_another_game_is_refused_and_the_game_goes_on() {
    let Some(_lock) = core_for_test() else { return };
    let (other, game) = (Game::that_saves(), Game::test_disc("cue"));
    let slot = StateSlotId::Numbered(0);
    let mut playing = other.start(true);
    playing.save_in_game();
    let frame = RgbaFrameBuffer::default();
    playing
        .saves
        .save_slot(&mut playing.session, slot, &frame, None)
        .unwrap();
    playing.quit();

    let mut playing = game.start(true);
    playing.run(HeldInput::None, 60);
    let before = playing.session.serialize().unwrap();
    for name in ["nostyra-slot0.state", "nostyra-slot0.json"] {
        std::fs::copy(other.file(name), game.file(name)).unwrap();
    }
    playing.session.take_core_messages();
    let (status, _) = playing.saves.load_state(&mut playing.session);
    assert_eq!(status, "Load failed");
    assert!(playing.session.serialize().unwrap() == before, "untouched");
    playing.run(HeldInput::None, 1);
    let messages: Vec<String> = playing.session.take_core_messages().into_iter().collect();
    assert_eq!(messages, ["This save state was made with another disc."]);
    playing.run(HeldInput::None, 60);
}
