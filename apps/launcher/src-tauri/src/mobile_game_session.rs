//! Both native frontends call on one emulation thread, which owns the core.
use crate::{
    mobile_pad_input::{DualShockInput, PadInput},
    mobile_save_checkpoint,
    mobile_state_slots::StateSlots,
};

mod pad;
mod rewind;
use libretro_host::{
    AudioSink, AvEnable, CoreSession, InputSource, PixelFormat, SessionConfig, VideoFrame,
    VideoSink,
};
#[cfg(target_os = "android")]
pub(crate) use rewind::Step;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    thread::ThreadId,
};

static SESSION_OWNER: Mutex<Option<ThreadId>> = Mutex::new(None);

thread_local! { pub(crate) static SESSION: RefCell<Option<GameSession>> = const { RefCell::new(None) }; }

#[derive(Default)]
pub(crate) struct Output {
    pub(crate) pixels: Vec<i32>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) audio: Vec<i16>,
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
impl InputSource for PadInput {
    fn poll(&mut self) {}
    fn state(&mut self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        PadInput::state(self, port, device, index, id)
    }
}
pub(crate) struct GameSession {
    achievements: Option<crate::mobile_achievements::Session>,
    pub(crate) core: CoreSession,
    pub(crate) output: Output,
    pub(crate) slots: StateSlots,
    save_dir: PathBuf,
    journal_dir: PathBuf,
    last: [Option<Vec<u8>>; 2],
    pub(crate) recovered: bool,
    sticks: [i16; 4],
    analog: bool,
    analog_device: Option<u32>,
    dual_shock: DualShockInput,
    rewind_supported: bool,
    rewind: Option<rewind::History>,
    rewind_preview: bool,
    #[cfg(feature = "ios-bench")]
    pub(crate) frame_timing: crate::mobile_frame_timing::FrameTimingHistogram,
}
impl GameSession {
    fn open(
        core: &Path,
        rom: &Path,
        system: &Path,
        save: &Path,
        journal: &Path,
        states: PathBuf,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(system).map_err(|e| e.to_string())?;
        let recovered = mobile_save_checkpoint::recover(save, journal)
            .map_err(|e| e.to_string())?
            || mobile_save_checkpoint::needs_resave(journal);
        std::fs::create_dir_all(save).map_err(|e| e.to_string())?;
        let core_id = crate::mobile_core_library_id::core_id_from_library_path(core);
        // Direct JNI opens can bypass the launcher and its one-time notice.
        #[cfg(target_os = "android")]
        if core_id == Some(system_catalog::GENESIS.default_core_id)
            && !crate::mobile_game_launch::has_active_launch()
            && rom
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| system_catalog::GENESIS.extensions.contains(&ext))
        {
            crate::mobile_core_change_backup::preserve(save, journal, "local")
                .map_err(|e| e.to_string())?;
        }
        let rewind_supported = core_id.is_some_and(system_catalog::mobile_core_rewinds);
        let analog_device = core_id.and_then(system_catalog::mobile_analog_pad_device);
        let core_options: Vec<_> = core_id
            .and_then(system_catalog::core)
            .into_iter()
            .flat_map(|spec| spec.fixed_options)
            .chain(
                core_id
                    .into_iter()
                    .flat_map(system_catalog::mobile_core_options),
            )
            .map(|&(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let mut core = CoreSession::load(SessionConfig {
            core_path: core,
            rom_path: rom,
            system_dir: system,
            save_dir: save,
            rom_data: None,
            staging_dir: None,
            core_options: &core_options,
            hw_render: None,
            keep_library_loaded: false,
            stage_content: false,
        })
        .map_err(|e| e.to_string())?;
        let mut last: [Option<Vec<u8>>; 2] = [None, None];
        if let Some(region) = core.save_ram_mut() {
            load_region(&save.join(ipc_protocol::SRAM_FILE_NAME), region)?;
            last[0] = Some(region.to_vec());
        }
        if let Some(region) = core.rtc_mut() {
            load_region(&save.join(ipc_protocol::RTC_FILE_NAME), region)?;
            last[1] = Some(region.to_vec());
        }
        let slots = StateSlots::open(
            core_id.unwrap_or_default(),
            save,
            states,
            rom,
            &core.core_info().name,
        )
        .map_err(|e| e.to_string())?;
        let achievements = crate::mobile_achievements::take()
            .and_then(|launch| crate::mobile_achievements::Session::new(launch, &core));
        #[cfg(feature = "ios-bench")]
        let frame_timing = {
            tracing::info!("nostyra-ios-bench-enabled");
            crate::mobile_frame_timing::FrameTimingHistogram::new(core.av_info().timing.fps)
        };
        Ok(Self {
            achievements,
            core,
            output: Output::default(),
            slots,
            save_dir: save.to_owned(),
            journal_dir: journal.to_owned(),
            last,
            recovered,
            sticks: [0; 4],
            analog: false,
            analog_device,
            dual_shock: DualShockInput::default(),
            rewind_supported,
            rewind: None,
            rewind_preview: false,
            #[cfg(feature = "ios-bench")]
            frame_timing,
        })
    }
    pub(crate) fn flush(&mut self) -> Result<(), String> {
        let sram = self.core.save_ram_mut().map(|region| region.to_vec());
        let current = [sram, self.core.rtc_mut().map(|region| region.to_vec())];
        if current == self.last {
            return Ok(());
        }
        mobile_save_checkpoint::checkpoint(
            &self.save_dir,
            &self.journal_dir,
            [current[0].as_deref(), current[1].as_deref()],
        )
        .map_err(|e| e.to_string())?;
        self.last = current;
        Ok(())
    }
}
fn load_region(path: &Path, region: &mut [u8]) -> Result<(), String> {
    match std::fs::read(path) {
        Ok(saved) => {
            if saved.len() > region.len() {
                return Err(format!(
                    "save file is larger than core memory: {}",
                    path.display()
                ));
            }
            region[..saved.len()].copy_from_slice(&saved);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn open(
    core: PathBuf,
    rom: PathBuf,
    system: PathBuf,
    save: PathBuf,
    journal: PathBuf,
    states: PathBuf,
) -> Result<(), String> {
    let mut owner = SESSION_OWNER
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if owner.is_some() {
        return Err("Session already open".into());
    }
    *owner = Some(std::thread::current().id());
    drop(owner);
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_some() {
            return Err("Session already open".into());
        }
        *s = Some(GameSession::open(
            &core, &rom, &system, &save, &journal, states,
        )?);
        Ok(())
    })
}

pub(crate) fn frame(buttons: u32, video: bool, audio_enabled: bool) -> Result<(), String> {
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().ok_or("No active session")?;
        s.core.set_av_enable(AvEnable {
            video,
            audio: audio_enabled,
        });
        let mut audio = AudioProxy(std::mem::take(&mut s.output.audio));
        audio.0.clear();
        let mut input = PadInput {
            buttons: if s.analog {
                s.dual_shock.buttons_for_frame(buttons)
            } else {
                buttons
            },
            sticks: s.sticks,
            analog: s.analog,
        };
        #[cfg(feature = "ios-bench")]
        let run_started = std::time::Instant::now();
        let result = s.core.run_frame(&mut s.output, &mut audio, &mut input);
        #[cfg(feature = "ios-bench")]
        if result.is_ok() {
            s.frame_timing.record(run_started.elapsed());
        }
        s.output.audio = audio.0;
        result.map_err(|_| "Core failed")?;
        let preview = std::mem::take(&mut s.rewind_preview);
        if let Some(achievements) = s.achievements.as_mut().filter(|_| !preview) {
            achievements.frame(&s.core);
        }
        Ok(())
    })
}
pub(crate) fn notice() -> Option<String> {
    SESSION.with(|s| {
        s.borrow_mut().as_mut().and_then(|session| {
            session
                .achievements
                .as_mut()
                .and_then(|achievements| achievements.take_notice())
        })
    })
}
pub(crate) fn idle() {
    SESSION.with(|s| {
        if let Some(achievements) = s
            .borrow_mut()
            .as_mut()
            .and_then(|s| s.achievements.as_mut())
        {
            achievements.idle();
        }
    });
}

struct AudioProxy(Vec<i16>);
impl AudioSink for AudioProxy {
    fn samples(&mut self, s: &[i16]) {
        let n = 192_000usize.saturating_sub(self.0.len()).min(s.len());
        self.0.extend_from_slice(&s[..n]);
    }
}

struct CloseSession {
    owner: Option<MutexGuard<'static, Option<ThreadId>>>,
    started_at: i64,
    duration_s: i64,
}

impl Drop for CloseSession {
    fn drop(&mut self) {
        if let Some(mut owner) = self.owner.take() {
            *owner = None;
        }
        crate::mobile_game_launch::finished(self.started_at, self.duration_s);
    }
}

pub(crate) fn close(started_at: i64, duration_s: i64) {
    let owner = SESSION_OWNER
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if *owner != Some(std::thread::current().id()) {
        return;
    }
    let _close = CloseSession {
        owner: Some(owner),
        started_at,
        duration_s,
    };
    SESSION.with(|s| {
        s.borrow_mut().take();
    });
}
impl GameSession {
    pub(crate) fn state(&mut self, slot: i32, load: bool) -> Result<i32, String> {
        if load {
            self.slots.load(slot, &mut self.core)?;
            self.restore_pad_device();
            self.clear_rewind();
            if let Some(achievements) = &mut self.achievements {
                achievements.state_loaded();
            }
        } else {
            self.slots.save(slot, &mut self.core)?;
        }
        Ok(self.slots.occupied())
    }
    pub(crate) fn range(&self) -> i32 {
        let (first, last) = self.slots.range();
        (i32::from(first) << 8) | i32::from(last)
    }
}
