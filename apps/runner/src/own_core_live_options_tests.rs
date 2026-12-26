//! Options of our cores that change while a game runs, through the session the runner uses.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::sync::PoisonError;

use libretro_host::{CoreSession, NullAudioSink};
use system_catalog::NOSTYRA_NDS;
use video_renderer::RgbaFrameBuffer;

use crate::real_core_session_loader::{core_built, how_to_get, load_session};
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};

/// The picture and the state after `frames` more frames.
fn run(session: &mut CoreSession, frames: u32) -> (Vec<u8>, Vec<u8>) {
    let (mut video, mut audio) = (RgbaFrameBuffer::default(), NullAudioSink::default());
    let mut input = HeldInput::None;
    for _ in 0..frames {
        session
            .run_frame(&mut video, &mut audio, &mut input)
            .unwrap();
    }
    (video.pixels().to_vec(), session.serialize().unwrap())
}

/// The lid is a bit that the console shows to the game, so the state of a folded console is
/// another one; the thread that draws may change nothing that can be seen.
#[test]
fn the_lid_closes_while_a_game_runs_and_the_drawing_thread_may_go() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_NDS.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_NDS.id));
        return;
    }
    let dir = scratch("live-options");
    let rom = repo("test-assets/roms/nostyra-test.nds");
    let mut session = load_session(NOSTYRA_NDS.id, &rom, dir.path());
    let lid = NOSTYRA_NDS.lid.unwrap();
    let thread = &NOSTYRA_NDS.player_options[0];
    let (_, start) = run(&mut session, 30);

    let mut after = |options: &[(&str, &str)]| {
        for (key, value) in options {
            assert!(session.set_core_option(key, value), "{key}");
        }
        session.unserialize(&start).unwrap();
        run(&mut session, 5)
    };
    let open = after(&[]);
    let closed = after(&[(lid.key, lid.value(true))]);
    assert!(closed.1 != open.1, "the game can tell");
    let opened = after(&[(lid.key, lid.value(false))]);
    assert!(opened == open, "as if nothing had been");
    for (value, _) in thread.values {
        assert!(after(&[(thread.key, value)]) == open, "{value}");
    }
}
