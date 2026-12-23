//! Reading SDL's event queue without SDL's own pump.
//!
//! Once SDL video is up (an OpenGL core), SDL's pump also runs the OS event loop. On
//! macOS that dispatches Cocoa events from inside a winit handler, and winit aborts
//! the process on a nested event. winit's loop already dispatches those events.

use sdl3::event::Event;
use sdl3::sys::events::{SDL_PeepEvents, SDL_EVENT_FIRST, SDL_EVENT_LAST, SDL_GETEVENT};
use sdl3::sys::init::{SDL_InitFlags, SDL_WasInit, SDL_INIT_VIDEO};
use sdl3::EventPump;

/// True while SDL's video subsystem is initialised.
pub fn sdl_video_active() -> bool {
    // SAFETY: plain query of SDL's subsystem flags.
    unsafe { SDL_WasInit(SDL_INIT_VIDEO) != SDL_InitFlags(0) }
}

/// Takes the next event already in SDL's queue; never runs the OS event loop. The
/// caller updates the gamepads itself. SIGINT / SIGTERM never arrive as `Quit` here
/// (SDL's pump sends it), see `SdlGlProvider::sdl`. The pump argument proves that SDL events are initialised.
pub fn next_queued_event(_pump: &mut EventPump) -> Option<Event> {
    let mut raw = std::mem::MaybeUninit::uninit();
    // SAFETY: SDL writes one event when it returns 1, and only then is it read.
    unsafe {
        let got = SDL_PeepEvents(
            raw.as_mut_ptr(),
            1,
            SDL_GETEVENT,
            SDL_EVENT_FIRST.into(),
            SDL_EVENT_LAST.into(),
        );
        (got == 1).then(|| Event::from_ll(raw.assume_init()))
    }
}
