//! SDL3 for audio + gamepads; winit owns the game window and the OS event loop.
//!
//! Software cores never initialise the SDL video subsystem. OpenGL cores do (lazily,
//! in `hw_render_setup`): it owns one hidden 1×1 window holding their GL context,
//! which is never shown or swapped. Either way SDL never runs the Windows message
//! loop (`SDL_WINDOWS_ENABLE_MESSAGELOOP=0`): winit's loop dispatches every message
//! of this thread, the hidden window's included. [`SdlRuntime::pump`] still pumps
//! SDL's own event queue (gamepad hotplug, buttons/axes, SIGINT quit) on the main
//! thread before each emulated frame. On macOS with an OpenGL core it must not let SDL
//! run the Cocoa event loop (see `bypass_cocoa_pump`).

use input_mapping::JoypadInputSource;
use sdl3::event::Event;
use sdl3::{AudioSubsystem, EventPump, GamepadSubsystem, Sdl};

/// SDL hints for the whole process; set before any SDL init (the GL provider may
/// initialise SDL during `CoreSession::load`, before [`SdlRuntime::init`]).
/// Idempotent.
pub fn set_process_hints() {
    sdl3::hint::set("SDL_WINDOWS_ENABLE_MESSAGELOOP", "0");
    // SDL's only window (GL cores) is hidden, so SDL can't know our focus; the
    // runner decides.
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
}

pub struct SdlRuntime {
    _sdl: Sdl,
    /// For [`GamepadSubsystem::update`] when SDL's own pump is bypassed.
    gamepad: GamepadSubsystem,
    audio: Option<AudioSubsystem>,
    event_pump: EventPump,
}

impl SdlRuntime {
    /// Initialises SDL. Gamepads are required; audio is optional (no device on
    /// CI or a broken driver → runner falls back to wall-clock pacing).
    pub fn init() -> anyhow::Result<(Self, GamepadSubsystem)> {
        set_process_hints();
        let sdl = sdl3::init()?;
        let gamepad = sdl.gamepad()?;
        let audio = sdl
            .audio()
            .inspect_err(|err| tracing::warn!(%err, "SDL audio unavailable; running without sound"))
            .ok();
        let event_pump = sdl.event_pump()?;
        Ok((
            Self {
                _sdl: sdl,
                gamepad: gamepad.clone(),
                audio,
                event_pump,
            },
            gamepad,
        ))
    }

    pub fn audio(&self) -> Option<&AudioSubsystem> {
        self.audio.as_ref()
    }

    /// Drains SDL events into `input` (hotplug, button and trigger events for the
    /// pause menu and pad hotkeys).
    /// Returns true if SDL asked to quit.
    pub fn pump(&mut self, input: &mut JoypadInputSource) -> bool {
        let mut quit = false;
        let bypass_cocoa = self.bypass_cocoa_pump();
        while let Some(event) = self.next_event(bypass_cocoa) {
            match event {
                Event::GamepadAdded { which, .. } => input.gamepads_mut().on_added(which),
                Event::GamepadRemoved { which, .. } => input.gamepads_mut().on_removed(which),
                Event::GamepadButtonDown { button, .. } => {
                    input.gamepads_mut().on_button(button, true)
                }
                Event::GamepadButtonUp { button, .. } => {
                    input.gamepads_mut().on_button(button, false)
                }
                Event::GamepadAxisMotion {
                    which, axis, value, ..
                } => input.gamepads_mut().on_axis(which, axis, value),
                Event::Quit { .. } => quit = true,
                _ => {}
            }
        }
        quit
    }

    /// True when SDL's pump would run the Cocoa event loop (macOS with an OpenGL core):
    /// `pump` runs inside a winit handler, where a nested Cocoa event aborts the process.
    /// Reads the pads here, as SDL's pump would have done.
    fn bypass_cocoa_pump(&self) -> bool {
        let bypass = cfg!(target_os = "macos") && hw_render_gl::sdl_video_active();
        if bypass {
            self.gamepad.update();
        }
        bypass
    }

    fn next_event(&mut self, bypass_cocoa: bool) -> Option<Event> {
        if bypass_cocoa {
            hw_render_gl::next_queued_event(&mut self.event_pump)
        } else {
            self.event_pump.poll_event()
        }
    }
}
