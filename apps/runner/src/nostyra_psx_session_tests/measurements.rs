//! What a real game costs (never commit one): `NOSTYRA_PSX_GAME=<path to a .cue> cargo test
//! --release -p nostyra-runner nostyra_psx_measurements -- --ignored --nocapture`.

use std::time::Instant;

use libretro_host::AudioSink;
use system_catalog::SaveStateQuality::Deterministic;

use super::*;
use crate::emulation_main_loop::run_ahead::{RealFrameHooks, RunAhead};
use crate::rewind_core_tests::{measure_history, PlayInput};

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

/// State size, time per picture with run-ahead, and seconds of rewind in 64 MiB. Also whether
/// the motors of the pad reach the runner.
#[test]
#[ignore = "measurement; run with --release -- --ignored --nocapture"]
fn nostyra_psx_measurements() {
    let Some(_lock) = core_for_test() else { return };
    let Some(rom) = std::env::var_os("NOSTYRA_PSX_GAME") else {
        eprintln!("skipped: set NOSTYRA_PSX_GAME");
        return;
    };
    let game = Game::new(rom.into());
    let mut playing = game.start(false);
    let session = &mut playing.session;
    let mut video = video_renderer::RgbaFrameBuffer::default();
    let mut input = PlayInput { frame: 0 };
    for frames in [0, 1, 2] {
        let mut ahead = RunAhead::new(frames, session, Deterministic);
        let mut hooks = Hooks::default();
        let mut shaking = 0;
        let mut times: Vec<f64> = (0..3600)
            .map(|_| {
                input.frame += 1;
                let started = Instant::now();
                ahead
                    .run_tick(1, session, &mut video, &mut input, &mut hooks)
                    .unwrap();
                shaking += u32::from(session.rumble(0) != [0; 2]);
                started.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let average = times.iter().sum::<f64>() / times.len() as f64;
        eprintln!(
            "run-ahead {frames}: {average:.2} ms per picture on average, {:.2} ms for 99 of 100, \
             the pad shook during {shaking} of 3600",
            times[times.len() * 99 / 100]
        );
    }
    let label = game.rom.file_name().unwrap().to_string_lossy().into_owned();
    measure_history(session, &label, 60);
}
