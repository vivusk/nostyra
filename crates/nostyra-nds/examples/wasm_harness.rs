//! The core as a plain WebAssembly module, for Node: to measure its speed, and to compare
//! the states that come out with those of the native build.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

use std::cell::RefCell;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_nds_libretro::console::Console;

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

/// Makes room for `size` bytes and returns where they go.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(size: usize) -> *mut u8 {
    HARNESS.with_borrow_mut(|harness| {
        harness.buffer = vec![0; size];
        harness.buffer.as_mut_ptr()
    })
}

/// Starts the game in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn start() -> bool {
    HARNESS.with_borrow_mut(|harness| {
        harness.console = Console::start(&harness.buffer).ok();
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
            console.audio().clear();
        }
    });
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

fn main() {}
