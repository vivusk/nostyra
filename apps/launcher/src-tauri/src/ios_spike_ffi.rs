//! Debug-only synchronous spike. The calling thread owns the core for its full lifetime.
use libretro_host::{
    AudioSink, CoreSession, NullInputSource, PixelFormat, SessionConfig, VideoFrame, VideoSink,
};
use std::{
    ffi::{c_char, CStr},
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Output {
    pixels: Vec<i32>,
    width: u32,
    height: u32,
    audio: Vec<i16>,
}
impl VideoSink for Output {
    fn frame(&mut self, frame: &VideoFrame<'_>) {
        self.width = frame.width;
        self.height = frame.height;
        self.pixels.clear();
        for y in 0..frame.height {
            for pixel in frame.row(y).chunks_exact(frame.format.bytes_per_pixel()) {
                let (r, g, b) = match frame.format {
                    PixelFormat::Rgb1555 => {
                        let p = u16::from_ne_bytes([pixel[0], pixel[1]]);
                        (
                            ((p >> 10) & 31) as u32 * 255 / 31,
                            ((p >> 5) & 31) as u32 * 255 / 31,
                            (p & 31) as u32 * 255 / 31,
                        )
                    }
                    PixelFormat::Rgb565 => {
                        let p = u16::from_ne_bytes([pixel[0], pixel[1]]);
                        (
                            ((p >> 11) & 31) as u32 * 255 / 31,
                            ((p >> 5) & 63) as u32 * 255 / 63,
                            (p & 31) as u32 * 255 / 31,
                        )
                    }
                    PixelFormat::Xrgb8888 => {
                        let p = u32::from_ne_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
                        ((p >> 16) & 255, (p >> 8) & 255, p & 255)
                    }
                    PixelFormat::Rgba8888 => (pixel[0] as u32, pixel[1] as u32, pixel[2] as u32),
                };
                self.pixels.push((0xff000000 | r << 16 | g << 8 | b) as i32);
            }
        }
    }
    fn dupe(&mut self, _: u32, _: u32) {}
}
impl AudioSink for Output {
    fn samples(&mut self, samples: &[i16]) {
        let available = 192_000usize.saturating_sub(self.audio.len());
        self.audio
            .extend_from_slice(&samples[..samples.len().min(available)]);
    }
}
type Present = extern "C" fn(*const i32, u32, u32, *const i16, usize, f64) -> bool;

/// Swift holds the two C strings alive until the emulation loop returns.
#[no_mangle]
unsafe extern "C" fn nostyra_spike_run(
    core: *const c_char,
    rom: *const c_char,
    present: Present,
) -> bool {
    std::panic::catch_unwind(|| {
        if core.is_null() || rom.is_null() {
            return false;
        }
        // SAFETY: both paths are non-null and passed via nested Swift withCString calls.
        let (core, rom) = unsafe { (CStr::from_ptr(core), CStr::from_ptr(rom)) };
        let (Ok(core), Ok(rom)) = (core.to_str(), rom.to_str()) else {
            return false;
        };
        match run(Path::new(core), Path::new(rom), present) {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(%error,"spike failed");
                false
            }
        }
    })
    .unwrap_or(false)
}

fn run(core_path: &Path, rom_path: &Path, present: Present) -> anyhow::Result<()> {
    let scratch = std::env::temp_dir();
    let mut core = CoreSession::load(SessionConfig {
        core_path,
        rom_path,
        system_dir: &scratch,
        save_dir: &scratch,
        rom_data: None,
        staging_dir: None,
        core_options: &[],
        hw_render: None,
        keep_library_loaded: false,
        stage_content: false,
    })?;
    let timing = core.av_info().timing;
    let period = Duration::from_secs_f64(1.0 / timing.fps);
    let mut next = Instant::now();
    let mut video = Output::default();
    let mut pcm = Output::default();
    let mut total = Duration::ZERO;
    tracing::info!("Snes9x spike opened");
    for frame in 1u64.. {
        pcm.audio.clear();
        let start = Instant::now();
        core.run_frame(&mut video, &mut pcm, &mut NullInputSource)?;
        total += start.elapsed();
        if frame % 300 == 0 {
            tracing::info!(
                mean_us = total.as_micros() as u64 / frame,
                "Snes9x retro_run"
            );
        }
        if !present(
            video.pixels.as_ptr(),
            video.width,
            video.height,
            pcm.audio.as_ptr(),
            pcm.audio.len(),
            timing.sample_rate,
        ) {
            break;
        }
        next += period;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        next = next.max(Instant::now() - period);
    }
    Ok(())
}

/// Verify that the hosted XCTest bundle resolves launcher symbols.
#[no_mangle]
extern "C" fn nostyra_spike_abi() -> u32 {
    1
}
