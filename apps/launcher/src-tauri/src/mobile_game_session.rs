//! Both native frontends call on one emulation thread, which owns the core.
use crate::{
    mobile_core_notices::CoreNotices,
    mobile_game_saves::{core_files, CoreFiles, GameSaves},
    mobile_pad_input::{AnalogPad, PadInput},
    mobile_save_checkpoint,
    mobile_state_slots::StateSlots,
};

mod pad;
mod rewind;
use libretro_host::{
    AudioSink, AvEnable, CoreSession, PixelFormat, SessionConfig, VideoFrame, VideoSink,
};
#[cfg(target_os = "android")]
pub(crate) use rewind::Step;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    thread::ThreadId,
};

/// Android calls what the Rust runtime of our own cores registered for the end of a thread,
/// also after the library is gone: leaving a game ended the whole app.
fn stays_mapped(core: Option<&system_catalog::CoreSpec>) -> bool {
    cfg!(target_os = "android") && is_ours(core)
}

fn is_ours(core: Option<&system_catalog::CoreSpec>) -> bool {
    core.is_some_and(|core| core.source == system_catalog::CoreSource::Bundled)
}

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
        // Most of our own cores hand over what the screen wants already.
        if frame.format == PixelFormat::Xrgb8888 {
            let opaque = |&pixel| (u32::from_ne_bytes(pixel) | 0xff00_0000) as i32;
            for y in 0..frame.height {
                let (row, _) = frame.row(y).as_chunks();
                self.pixels.extend(row.iter().map(opaque));
            }
            return;
        }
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
                    PixelFormat::Xrgb8888 => (pixel[2] as u32, pixel[1] as u32, pixel[0] as u32),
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
pub(crate) struct GameSession {
    achievements: Option<crate::mobile_achievements::Session>,
    pub(crate) core: CoreSession,
    pub(crate) output: Output,
    pub(crate) slots: StateSlots,
    saves: GameSaves,
    /// The core failed in a frame: what it left on disk may not be whole.
    core_failed: bool,
    pub(crate) recovered: bool,
    sticks: [i16; 4],
    analog: Option<AnalogPad>,
    /// The core reads the sticks without a switch.
    sticks_always_on: bool,
    pen: Option<[i16; 2]>,
    spec: Option<&'static system_catalog::CoreSpec>,
    /// Said by the core at the start, about a save file it cannot use.
    core_notice: Option<String>,
    core_notices: CoreNotices,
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
        if core_id == Some(system_catalog::GENESIS.standard_core_id)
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
        let spec = core_id.and_then(system_catalog::core);
        let graphics = crate::mobile_game_launch::graphics_option();
        let core_options: Vec<_> = spec
            .into_iter()
            .flat_map(|spec| spec.fixed_options)
            .chain(
                core_id
                    .into_iter()
                    .flat_map(system_catalog::mobile_core_options),
            )
            .copied()
            .chain(graphics)
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let mut saves = GameSaves::prepare(
            save,
            journal,
            spec,
            rom,
            crate::mobile_resume_location::account_of_state_dir(&states),
        );
        let mut core = CoreSession::load(SessionConfig {
            core_path: core,
            rom_path: rom,
            system_dir: system,
            save_dir: save,
            rom_data: None,
            staging_dir: None,
            core_options: &core_options,
            hw_render: None,
            keep_library_loaded: stays_mapped(spec),
            stage_content: false,
            rumble: spec.is_some_and(|spec| spec.rumble),
        })
        .map_err(|e| e.to_string())?;
        if spec.is_some_and(system_catalog::CoreSpec::copies_game_file) {
            core.drop_rom_data();
        }
        if let Some(region) = core.save_ram_mut() {
            saves.load_save(region)?;
        }
        if let Some(region) = core.rtc_mut() {
            saves.load_clock(region)?;
        }
        // Another core may answer with its battery RAM.
        let mut core_notice = None;
        if GameSaves::core_has_files(spec) {
            saves.core_loaded_its_files(core_files(&mut core));
            core_notice = Some(core.take_core_messages().join("\n")).filter(|s| !s.is_empty());
        }
        // Ours say at the start what the player has to know. Others greet, or miss files
        // that they do without.
        if !is_ours(spec) {
            core.take_core_messages();
        }
        let slots = StateSlots::open(
            core_id.unwrap_or_default(),
            save,
            states,
            rom,
            &core.core_info().name,
            saves.writes_core_files(),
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
            saves,
            core_failed: false,
            recovered,
            sticks: [0; 4],
            analog: core_id.and_then(AnalogPad::of_core),
            sticks_always_on: core_id.is_some_and(system_catalog::mobile_sticks_always_on),
            pen: None,
            spec,
            core_notice,
            core_notices: CoreNotices::default(),
            rewind_supported,
            rewind: None,
            rewind_preview: false,
            #[cfg(feature = "ios-bench")]
            frame_timing,
        })
    }
    pub(crate) fn flush(&mut self) -> Result<(), String> {
        let save = self.core.save_ram_mut().map(|region| region.to_vec());
        let clock = self.core.rtc_mut().map(|region| region.to_vec());
        // Our PlayStation core writes memory card 2 by itself, the Dreamcast's all four, a
        // second or two after the game has saved. The app may not live that long in the
        // background.
        let mut files = CoreFiles::new();
        if self.saves.writes_core_files() {
            files = core_files(&mut self.core);
        }
        self.saves.flush(save, clock, files)
    }

    /// One-time message about states or saves of this game.
    pub(crate) fn take_notice(&mut self) -> Option<String> {
        let notices = [self.slots.take_notice(), self.core_notice.take()];
        let notices: Vec<_> = notices.into_iter().flatten().collect();
        (!notices.is_empty()).then(|| notices.join("\n"))
    }

    /// Motors of the pad in port 1: the strong one in the high half, the weak one in the low
    /// half. They turn until the core says otherwise.
    pub(crate) fn rumble(&self) -> u32 {
        let [strong, weak] = self.core.rumble(0);
        u32::from(strong) << 16 | u32::from(weak)
    }

    /// Unloads the core, which may write save files of its own, then finishes the saves.
    fn finish(self) {
        let Self {
            achievements,
            core,
            saves,
            core_failed,
            ..
        } = self;
        drop(achievements);
        drop(core);
        if !core_failed {
            saves.closed();
        }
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
        let buttons = match &mut s.analog {
            Some(pad) => pad.buttons_for_frame(buttons),
            None => buttons,
        };
        let analog = s.sticks_always_on || s.analog.as_ref().is_some_and(AnalogPad::is_on);
        let mut input = PadInput::new(buttons, s.sticks, analog, s.pen);
        #[cfg(feature = "ios-bench")]
        let run_started = std::time::Instant::now();
        let result = s.core.run_frame(&mut s.output, &mut audio, &mut input);
        #[cfg(feature = "ios-bench")]
        if result.is_ok() {
            s.frame_timing.record(run_started.elapsed());
        }
        s.output.audio = audio.0;
        s.core_failed |= result.is_err();
        result.map_err(|_| "Core failed")?;
        let preview = std::mem::take(&mut s.rewind_preview);
        if let Some(achievements) = s.achievements.as_mut().filter(|_| !preview) {
            achievements.frame(&s.core);
        }
        Ok(())
    })
}
/// What to show over the running game: of the achievements, or else of the core. Asked for
/// after each frame.
pub(crate) fn notice() -> Option<String> {
    SESSION.with(|s| {
        let mut session = s.borrow_mut();
        let session = session.as_mut()?;
        let achievements = session.achievements.as_mut();
        achievements
            .and_then(|achievements| achievements.take_notice())
            .or_else(|| {
                let messages = session.core.take_core_messages();
                session
                    .core_notices
                    .notice(messages, std::time::Instant::now())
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
    let session = SESSION.with(|s| s.borrow_mut().take());
    if let Some(session) = session {
        session.finish();
    }
}
impl GameSession {
    pub(crate) fn state(&mut self, slot: i32, load: bool) -> Result<i32, String> {
        if load {
            self.slots.load(slot, &mut self.core)?;
            let core = &mut self.core;
            if let Some(pad) = &mut self.analog {
                pad.state_loaded(|device| core.set_controller_port_devices(&[device]));
            }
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
