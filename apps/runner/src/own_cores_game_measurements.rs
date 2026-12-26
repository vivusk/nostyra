//! What a real game costs on one of our cores (never commit one): `NOSTYRA_GAME=<path>
//! cargo test --release -p nostyra-runner own_core_game -- --ignored --nocapture`. The game's
//! file says which system it is for, or `NOSTYRA_GAME_SYSTEM=psp` where systems share an
//! extension. The PlayStation has measurements of its own.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use libretro_host::{AudioSink, CoreSession, NullAudioSink, SavestateContext};
use system_catalog::{
    analog_sticks_for, cores_for_system, multitap_for, AnalogSticks, CoreSpec,
    SaveStateQuality::Deterministic, SystemSpec,
};

use crate::emulation_main_loop::run_ahead::{RealFrameHooks, RunAhead};
use crate::netplay_synctest_core_tests::{run_synctest_on, SynctestRoom};
use crate::real_core_session_loader::load_session;
use crate::rewind_core_tests::{measure_history, PlayInput};
use crate::runner_real_core_suite::{scratch, CORE_LOCK};

/// Frames before anything counts: logos and title screens.
const START: u32 = 1200;
const FRAMES: u32 = 900;

#[derive(Default)]
struct Hooks {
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

    fn after_real_frame(&mut self, _session: &mut CoreSession, _state: Option<&[u8]>) {}
}

fn game() -> Option<(PathBuf, &'static SystemSpec, &'static CoreSpec)> {
    let Some(rom) = std::env::var_os("NOSTYRA_GAME").map(PathBuf::from) else {
        eprintln!("skipped: set NOSTYRA_GAME");
        return None;
    };
    let extension = rom.extension().unwrap().to_string_lossy().to_lowercase();
    let wanted = std::env::var("NOSTYRA_GAME_SYSTEM").ok();
    system_catalog::ALL_SYSTEMS.iter().find_map(|system| {
        if wanted.as_ref().is_some_and(|wanted| wanted != system.id) {
            return None;
        }
        let core = cores_for_system(system.id)
            .into_iter()
            .find(|c| c.experimental)?;
        let fits = system.extensions.contains(&extension.as_str());
        fits.then_some((rom.clone(), *system, core))
    })
}

fn milliseconds(mut times: Vec<Duration>) -> String {
    times.sort();
    let average = times.iter().sum::<Duration>().as_secs_f64() * 1000.0 / times.len() as f64;
    let late = times[times.len() * 99 / 100].as_secs_f64() * 1000.0;
    format!("{average:.2} ms on average, {late:.2} ms for 99 of 100")
}

/// Time per picture with run-ahead, for a state to be taken and loaded, and seconds of rewind
/// in the usual 64 MiB.
#[test]
#[ignore = "measurement; run with --release -- --ignored --nocapture"]
fn own_core_game_costs() {
    let Some((rom, _, core)) = game() else { return };
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = scratch("own-core-game");
    let mut session = load_session(core.id, &rom, dir.path());
    let session = &mut session;
    let name = rom.file_stem().unwrap().to_string_lossy().into_owned();
    let mut video = video_renderer::RgbaFrameBuffer::default();
    let mut input = PlayInput { frame: 0 };
    let mut hooks = Hooks::default();
    for frames in [0, 0, 1, 2] {
        let count = if input.frame == 0 { START } else { FRAMES };
        let mut ahead = RunAhead::new(frames, session, Deterministic);
        let mut tick = || {
            input.frame += 1;
            let started = Instant::now();
            ahead
                .run_tick(1, session, &mut video, &mut input, &mut hooks)
                .unwrap();
            started.elapsed()
        };
        let times = (0..count).map(|_| tick()).collect();
        if count == FRAMES {
            eprintln!("M: {name}: run-ahead {frames}: {}", milliseconds(times));
        }
    }
    let context = SavestateContext::RunaheadSameInstance;
    let mut state = Vec::new();
    let (mut taking, mut loading) = (Vec::new(), Vec::new());
    for _ in 0..100 {
        input.frame += 1;
        session
            .run_frame(&mut video, &mut hooks.muted, &mut input)
            .unwrap();
        let started = Instant::now();
        session.serialize_into(&mut state, context).unwrap();
        taking.push(started.elapsed());
        let started = Instant::now();
        session.unserialize_from(&state, context).unwrap();
        loading.push(started.elapsed());
    }
    eprintln!("M: {name}: taking a state: {}", milliseconds(taking));
    eprintln!("M: {name}: loading it: {}", milliseconds(loading));
    measure_history(session, &format!("M: {name}"), 15);
}

/// The rollback check of `own_cores_netplay_synctest_tests` with a real game.
#[test]
#[ignore = "measurement; run with --release -- --ignored --nocapture"]
fn own_core_game_synctest() {
    let Some((rom, system, core)) = game() else {
        return;
    };
    let most = multitap_for(core, system.id).map_or(2, |entry| entry.max_players.max(2));
    for players in [2, most] {
        let room = SynctestRoom {
            players,
            devices: &[],
            options: &[],
            analog: analog_sticks_for(system, core) != AnalogSticks::None,
        };
        let mismatches = run_synctest_on(core, &rom, &room).mismatches;
        let name = rom.file_stem().unwrap().to_string_lossy();
        eprintln!("SYNCTEST {name}: players={players} mismatches={mismatches}");
        assert_eq!(mismatches, 0);
    }
}
