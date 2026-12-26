//! The core as a plain WebAssembly module, for Node: to measure its speed, and to compare
//! the states that come out with those of the native build. Only for programs without a disc.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

#[path = "../tests/random/mod.rs"]
#[allow(dead_code)]
mod random;

use std::cell::RefCell;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_dreamcast_libretro::console::Console;

struct Harness {
    console: Option<Console>,
    /// Files on their way in and out.
    buffer: Vec<u8>,
}

thread_local! {
    static HARNESS: RefCell<Harness> = const {
        RefCell::new(Harness { console: None, buffer: Vec::new() })
    };
}

#[cfg(target_family = "wasm")]
mod clock {
    #[link(wasm_import_module = "clock")]
    unsafe extern "C" {
        /// Milliseconds.
        safe fn now() -> f64;
    }

    pub fn read() -> f64 {
        now()
    }
}

#[cfg(not(target_family = "wasm"))]
mod clock {
    pub fn read() -> f64 {
        0.0
    }
}

/// Makes room for `size` bytes and returns where they go.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(size: usize) -> *mut u8 {
    HARNESS.with_borrow_mut(|harness| {
        harness.buffer = vec![0; size];
        harness.buffer.as_mut_ptr()
    })
}

/// Starts the program in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn start(measures: bool) -> bool {
    HARNESS.with_borrow_mut(|harness| {
        harness.console = Console::with_program(std::mem::take(&mut harness.buffer)).ok();
        if let Some(console) = harness.console.as_mut().filter(|_| measures) {
            console.bus.profile.clock = Some(clock::read);
        }
        harness.console.is_some()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn run(frames: u32, video: bool) {
    HARNESS.with_borrow_mut(|harness| {
        let Some(console) = &mut harness.console else {
            return;
        };
        for _ in 0..frames {
            console.step(&Input::NONE, Outputs { video, audio: true });
        }
    });
}

/// Milliseconds for one kind of work since the last question: see `profile::Unit`.
#[unsafe(no_mangle)]
pub extern "C" fn cost(unit: usize) -> f64 {
    HARNESS.with_borrow_mut(|harness| {
        let time = harness
            .console
            .as_mut()
            .and_then(|console| console.bus.profile.time.get_mut(unit));
        time.map_or(0.0, std::mem::take)
    })
}

/// Puts the state into the buffer and returns its size.
#[unsafe(no_mangle)]
pub extern "C" fn save() -> usize {
    HARNESS.with_borrow_mut(|harness| {
        let Some(console) = &mut harness.console else {
            return 0;
        };
        harness.buffer = vec![0; console.state_size()];
        if console.save_state(&mut harness.buffer) {
            harness.buffer.len()
        } else {
            0
        }
    })
}

/// Where the buffer lies.
#[unsafe(no_mangle)]
pub extern "C" fn saved() -> *const u8 {
    HARNESS.with_borrow(|harness| harness.buffer.as_ptr())
}

/// Loads the state in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn load() -> bool {
    HARNESS.with_borrow_mut(|harness| {
        let Harness { console, buffer } = harness;
        console.as_mut().is_some_and(|c| c.load_state(buffer))
    })
}

/// What a random program leaves behind: see tests/random.
#[unsafe(no_mangle)]
pub extern "C" fn random_result(seed: u32) -> u64 {
    random::result(seed)
}

/// A number for the state in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn saved_hash() -> u64 {
    HARNESS.with_borrow(|harness| random::hash(&harness.buffer))
}
