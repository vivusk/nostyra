//! "Continue" and memory card 2. A state holds both cards, so loading an older one takes a
//! newer save away: the launcher warns when one of the two CRCs in the resume point is not
//! that of the file any more (`resume_point.rs`). Here: the runner writes CRCs that differ
//! then, and only then.

use ipc_protocol::{StateSidecar, StateSlotId};
use libretro_host::{AudioSink, SavestateContext};
use system_catalog::SaveStateQuality::Deterministic;
use video_renderer::RgbaFrameBuffer;

use super::*;
use crate::emulation_main_loop::rewind_playback::Rewind;
use crate::emulation_main_loop::run_ahead::{RealFrameHooks, RunAhead};

impl Game {
    /// Whether the cards on disk are other ones than those of the resume point.
    fn cards_differ_from_the_resume_point(&self) -> [bool; 2] {
        let sidecar = std::fs::read(self.file("nostyra-auto.json")).unwrap();
        let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
        let saved = [sidecar.sram_crc32, sidecar.save_file_crc32];
        let files = ["save.srm", CARD_2].map(|name| Some(crc_of(&self.file(name))));
        assert!(saved.iter().all(Option::is_some));
        std::array::from_fn(|i| saved[i] != files[i])
    }
}

/// The end of a session: resume point, last flush, the core closes.
fn quit_with_resume_point(mut playing: Playing) {
    playing
        .saves
        .save_slot(
            &mut playing.session,
            StateSlotId::Auto,
            &RgbaFrameBuffer::default(),
            None,
        )
        .unwrap();
    playing.quit();
}

#[test]
fn a_resume_point_knows_which_card_is_newer() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::that_saves();
    let mut playing = game.start(true);
    playing.save_in_game();
    quit_with_resume_point(playing);
    assert_eq!(game.saved_numbers(), [1, 1]);
    assert_eq!(game.cards_differ_from_the_resume_point(), [false; 2]);

    // Continue: both cards are the same after it, so there is still nothing to warn of.
    let mut playing = game.start(true);
    let load = |playing: &mut Playing| {
        let (session, id) = (&mut playing.session, StateSlotId::Auto);
        playing.saves.load_slot(session, id).unwrap();
    };
    load(&mut playing);
    playing.run(HeldInput::None, 150);
    playing.quit();
    assert_eq!(game.cards_differ_from_the_resume_point(), [false; 2]);

    // The same game from its start, without a resume point at the end: another save.
    let cards = ["save.srm", CARD_2].map(|name| std::fs::read(game.file(name)).unwrap());
    let mut playing = game.start(true);
    playing.save_in_game();
    playing.quit();
    assert_eq!(game.saved_numbers(), [2, 2]);
    assert_eq!(game.cards_differ_from_the_resume_point(), [true; 2]);
    let newer = std::fs::read(game.file("save.srm")).unwrap();
    std::fs::write(game.file("save.srm"), &cards[0]).unwrap();
    assert_eq!(game.cards_differ_from_the_resume_point(), [false, true]);
    std::fs::write(game.file("save.srm"), newer).unwrap();
    std::fs::write(game.file(CARD_2), &cards[1]).unwrap();
    assert_eq!(game.cards_differ_from_the_resume_point(), [true, false]);

    // What the warning is about: Continue goes back to both older cards.
    let mut playing = game.start(true);
    load(&mut playing);
    assert_eq!(playing.numbers(), [1, 1]);
    playing.quit();
    assert_eq!(game.saved_numbers(), [1, 1]);
}

/// The core plays without a card 2 that it cannot read. The file stays as it is, so a CRC of
/// the memory would never match it and every Continue would warn.
#[test]
fn a_resume_point_leaves_out_a_card_that_cannot_be_read() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::that_saves();
    std::fs::write(game.file(CARD_2), b"damaged").unwrap();
    let mut playing = game.start(true);
    playing.save_in_game();
    quit_with_resume_point(playing);
    let sidecar = std::fs::read(game.file("nostyra-auto.json")).unwrap();
    let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
    assert_eq!(sidecar.save_file_crc32, None);
    assert_eq!(sidecar.sram_crc32, Some(crc_of(&game.file("save.srm"))));
    assert_eq!(std::fs::read(game.file(CARD_2)).unwrap(), b"damaged");
}

/// Saved in the background while the game goes on: the program saves right before one of
/// them, so the card is newer than its file at that moment.
#[test]
fn periodic_resume_points_match_the_cards() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::that_saves();
    let mut playing = game.start(true);
    for number in 1..=2 {
        playing.save_in_game();
        playing
            .saves
            .save_resume_point_in_background(
                &mut playing.session,
                &RgbaFrameBuffer::default(),
                None,
            )
            .unwrap();
        playing.saves.wait_background_writes();
        playing.run(HeldInput::None, 150);
        assert_eq!(game.saved_numbers(), [number; 2], "while it runs");
        assert_eq!(game.cards_differ_from_the_resume_point(), [false; 2]);
    }
    playing.save_in_game();
    playing.quit();
    assert_eq!(game.saved_numbers(), [3, 3]);
    assert_eq!(game.cards_differ_from_the_resume_point(), [true; 2]);
}

/// What the loop does around real frames, as far as the cards are concerned.
struct Hooks {
    saves: GameSaveData,
    rewind: Rewind,
    muted: NullAudioSink,
}

impl RealFrameHooks for Hooks {
    fn before_real_frame(&mut self) {}

    fn audio_sink(&mut self) -> &mut (dyn AudioSink + 'static) {
        &mut self.muted
    }

    fn muted_sink(&mut self) -> &mut (dyn AudioSink + 'static) {
        &mut self.muted
    }

    fn after_real_frame(&mut self, session: &mut CoreSession, state: Option<&[u8]>) {
        self.saves.tick(session);
        self.rewind.after_real_frame(session, state, || None);
    }
}

#[test]
fn saves_with_run_ahead_and_rewind_reach_both_files() {
    let Some(_lock) = core_for_test() else { return };
    let config = config_layers::RewindConfig {
        enabled: true,
        buffer_mb: 64,
    };
    for frames_ahead in [0, 1, 2] {
        let game = Game::that_saves();
        let Playing {
            mut session,
            saves,
            _save_dir,
        } = game.start(true);
        let mut ahead = RunAhead::new(frames_ahead, &session, Deterministic);
        let mut hooks = Hooks {
            saves,
            rewind: Rewind::new(&config, &session, Deterministic),
            muted: NullAudioSink::default(),
        };
        let mut run = |session: &mut CoreSession, hooks: &mut Hooks, held, frames: u32| {
            let (mut video, mut input) = (NullVideoSink::default(), held);
            for _ in 0..frames {
                ahead
                    .run_tick(1, session, &mut video, &mut input, hooks)
                    .unwrap();
            }
        };
        for frames in [30, 60] {
            run(&mut session, &mut hooks, HeldInput::None, frames);
            run(&mut session, &mut hooks, HeldInput::B, 5);
        }
        run(&mut session, &mut hooks, HeldInput::None, 150);
        let file = std::fs::read(game.file(CARD_2)).unwrap();
        assert_eq!(number_on(&file), 2, "{frames_ahead} ahead");

        // Back to before the second save, as the player wants it: on both cards.
        let state = hooks.rewind.pop_captures(100).unwrap().to_vec();
        let context = SavestateContext::RunaheadSameInstance;
        session.unserialize_from(&state, context).unwrap();
        run(&mut session, &mut hooks, HeldInput::None, 150);
        let mut playing = Playing {
            session,
            saves: hooks.saves,
            _save_dir,
        };
        assert_eq!(playing.numbers(), [1, 1], "{frames_ahead} ahead");
        playing.save_in_game();
        quit_with_resume_point(playing);
        assert_eq!(game.saved_numbers(), [2, 2], "{frames_ahead} ahead");
        assert_eq!(game.cards_differ_from_the_resume_point(), [false; 2]);
    }
}
