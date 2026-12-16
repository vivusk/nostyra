//! JNI entry points run on the Android emulation thread, which owns the core.
use crate::{
    android_pad_input::{DualShockInput, PadInput},
    android_save_checkpoint,
    android_state_slots::StateSlots,
};

mod pad_jni;
mod rewind_jni;
mod state_jni;
use jni::{
    objects::{JClass, JString},
    sys::{jboolean, jdouble, jint, jintArray, jlong, jshortArray, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};
use libretro_host::{
    AudioSink, AvEnable, CoreSession, InputSource, PixelFormat, SessionConfig, VideoFrame,
    VideoSink,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Mutex,
    thread::ThreadId,
};

static SESSION_OWNER: Mutex<Option<ThreadId>> = Mutex::new(None);

thread_local! { static SESSION: RefCell<Option<GameSession>> = const { RefCell::new(None) }; }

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
impl InputSource for PadInput {
    fn poll(&mut self) {}
    fn state(&mut self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        PadInput::state(self, port, device, index, id)
    }
}
struct GameSession {
    achievements: Option<crate::android_achievements::Session>,
    core: CoreSession,
    output: Output,
    slots: StateSlots,
    save_dir: PathBuf,
    journal_dir: PathBuf,
    last: [Option<Vec<u8>>; 2],
    recovered: bool,
    sticks: [i16; 4],
    analog: bool,
    analog_device: Option<u32>,
    dual_shock: DualShockInput,
    rewind_supported: bool,
    rewind: Option<rewind_jni::History>,
    rewind_preview: bool,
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
        let recovered = android_save_checkpoint::recover(save, journal)
            .map_err(|e| e.to_string())?
            || android_save_checkpoint::needs_resave(journal);
        std::fs::create_dir_all(save).map_err(|e| e.to_string())?;
        let core_id = core
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.strip_prefix("libnostyra_"));
        // Direct JNI opens can bypass the launcher and its one-time notice.
        if core_id == Some(system_catalog::GENESIS.default_core_id)
            && !crate::android_game_launch::has_active_launch()
            && rom
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| system_catalog::GENESIS.extensions.contains(&ext))
        {
            crate::android_core_change_backup::preserve(save, journal, "local")
                .map_err(|e| e.to_string())?;
        }
        let rewind_supported = core_id.is_some_and(system_catalog::android_core_rewinds);
        let analog_device = core_id.and_then(system_catalog::android_analog_pad_device);
        let core_options: Vec<_> = core_id
            .and_then(system_catalog::core)
            .into_iter()
            .flat_map(|spec| spec.fixed_options)
            .chain(
                core_id
                    .into_iter()
                    .flat_map(system_catalog::android_core_options),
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
        let achievements = crate::android_achievements::take()
            .and_then(|launch| crate::android_achievements::Session::new(launch, &core));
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
        })
    }
    fn flush(&mut self) -> Result<(), String> {
        let sram = self.core.save_ram_mut().map(|region| region.to_vec());
        let current = [sram, self.core.rtc_mut().map(|region| region.to_vec())];
        if current == self.last {
            return Ok(());
        }
        android_save_checkpoint::checkpoint(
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
fn string(env: &mut JNIEnv<'_>, value: JString<'_>) -> Result<PathBuf, String> {
    env.get_string(&value)
        .map(|s| PathBuf::from(String::from(s)))
        .map_err(|e| e.to_string())
}
fn fail(env: &mut JNIEnv<'_>, error: String) {
    let _ = env.throw_new("java/lang/IllegalStateException", error);
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeOpen(
    mut env: JNIEnv,
    _: JClass,
    core: JString,
    rom: JString,
    system: JString,
    save: JString,
    journal: JString,
    states: JString,
) -> jboolean {
    let result = (|| {
        let mut owner = SESSION_OWNER
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if owner.is_some() {
            return Err("Session already open".into());
        }
        *owner = Some(std::thread::current().id());
        drop(owner);
        let core = string(&mut env, core)?;
        let rom = string(&mut env, rom)?;
        let system = string(&mut env, system)?;
        let save = string(&mut env, save)?;
        let journal = string(&mut env, journal)?;
        let states = string(&mut env, states)?;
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
    })();
    match result {
        Ok(()) => JNI_TRUE,
        Err(e) => {
            fail(&mut env, e);
            JNI_FALSE
        }
    }
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFrame(
    mut env: JNIEnv,
    _: JClass,
    buttons: jint,
    video: jboolean,
    audio: jboolean,
) -> jintArray {
    let video = video == JNI_TRUE;
    let audio_enabled = audio == JNI_TRUE;
    let result = SESSION.with(|s| {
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
                s.dual_shock.buttons_for_frame(buttons as u32)
            } else {
                buttons as u32
            },
            sticks: s.sticks,
            analog: s.analog,
        };
        let result = s.core.run_frame(&mut s.output, &mut audio, &mut input);
        s.output.audio = audio.0;
        result.map_err(|_| "Core failed")?;
        let preview = std::mem::take(&mut s.rewind_preview);
        if let Some(achievements) = s.achievements.as_mut().filter(|_| !preview) {
            achievements.frame(&s.core);
        }
        Ok::<_, &str>(())
    });
    if let Err(e) = result {
        fail(&mut env, e.into());
        return std::ptr::null_mut();
    }
    if !video {
        return std::ptr::null_mut();
    }
    SESSION.with(|s| {
        let s = s.borrow();
        let output = &s.as_ref().unwrap().output;
        match env.new_int_array(output.pixels.len() as i32).and_then(|a| {
            env.set_int_array_region(&a, 0, &output.pixels)?;
            Ok(a)
        }) {
            Ok(a) => a.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAchievementNotice(
    mut env: JNIEnv,
    _: JClass,
) -> jni::sys::jstring {
    let notice = SESSION.with(|s| {
        s.borrow_mut().as_mut().and_then(|session| {
            session
                .achievements
                .as_mut()
                .and_then(|achievements| achievements.take_notice())
        })
    });
    match notice {
        Some(notice) => env
            .new_string(notice)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAchievementIdle(
    _: JNIEnv,
    _: JClass,
) {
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
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRecovered(
    _: JNIEnv,
    _: JClass,
) -> jboolean {
    SESSION.with(|session| {
        if session.borrow().as_ref().is_some_and(|game| game.recovered) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeWidth(
    _: JNIEnv,
    _: JClass,
) -> jint {
    SESSION.with(|s| s.borrow().as_ref().map_or(0, |s| s.output.width as jint))
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeHeight(
    _: JNIEnv,
    _: JClass,
) -> jint {
    SESSION.with(|s| s.borrow().as_ref().map_or(0, |s| s.output.height as jint))
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFps(
    _: JNIEnv,
    _: JClass,
) -> jdouble {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map_or(60.0, |s| s.core.av_info().timing.fps)
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeRate(
    _: JNIEnv,
    _: JClass,
) -> jdouble {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map_or(48000.0, |s| s.core.av_info().timing.sample_rate)
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeAudio(
    env: JNIEnv,
    _: JClass,
) -> jshortArray {
    SESSION.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else {
            return std::ptr::null_mut();
        };
        match env
            .new_short_array(s.output.audio.len() as i32)
            .and_then(|a| {
                env.set_short_array_region(&a, 0, &s.output.audio)?;
                Ok(a)
            }) {
            Ok(a) => a.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    })
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeFlush(
    mut env: JNIEnv,
    _: JClass,
) -> jboolean {
    let r = SESSION.with(|s| {
        s.borrow_mut()
            .as_mut()
            .ok_or("No active session".to_string())?
            .flush()
    });
    match r {
        Ok(()) => JNI_TRUE,
        Err(e) => {
            fail(&mut env, e);
            JNI_FALSE
        }
    }
}
#[no_mangle]
pub extern "system" fn Java_com_nostyra_launcher_GameSession_nativeClose(
    _: JNIEnv,
    _: JClass,
    started_at: jlong,
    duration_s: jlong,
) {
    let mut owner = SESSION_OWNER
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if *owner != Some(std::thread::current().id()) {
        return;
    }
    SESSION.with(|s| {
        s.borrow_mut().take();
    });
    *owner = None;
    drop(owner);
    crate::android_game_launch::finished(started_at, duration_s);
}
