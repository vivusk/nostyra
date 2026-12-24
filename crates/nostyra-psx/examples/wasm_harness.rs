//! The core as a plain WebAssembly module: `wasm_tests` loads states into it, lets it run
//! and compares the states that come out with those of the native build.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

#[path = "../tests/support/test_disc.rs"]
mod test_disc;

use std::cell::RefCell;

use nostyra_core_kit::SavedState;
use nostyra_psx_libretro::console::Console;

struct Harness {
    console: Console,
    /// Files on their way in and out.
    buffer: Vec<u8>,
}

thread_local! {
    static HARNESS: RefCell<Harness> = RefCell::new(Harness {
        console: test_disc::with_discs(|path| Console::open(path, &|_| None, false))
            .unwrap_or_else(|_| Console::new(false)),
        buffer: Vec::new(),
    });
}

/// Makes room for `size` bytes and returns where they go.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(size: usize) -> *mut u8 {
    HARNESS.with_borrow_mut(|harness| {
        harness.buffer = vec![0; size];
        harness.buffer.as_mut_ptr()
    })
}

/// Starts the program in the buffer, to measure the speed.
#[unsafe(no_mangle)]
pub extern "C" fn start() -> bool {
    HARNESS.with_borrow_mut(|harness| harness.console.start_program(&harness.buffer))
}

#[unsafe(no_mangle)]
pub extern "C" fn run(frames: u32) {
    HARNESS.with_borrow_mut(|harness| {
        for _ in 0..frames {
            harness.console.run_frame();
            nostyra_core_kit::Machine::audio(&mut harness.console).clear();
        }
    });
}

/// Loads the state in the buffer, runs, and leaves the new state in its place. Returns its
/// size, or 0 if the state was refused.
#[unsafe(no_mangle)]
pub extern "C" fn go_on(frames: u32) -> usize {
    HARNESS.with_borrow_mut(|harness| {
        let Harness { console, buffer } = harness;
        if buffer.len() != console.state_size() || !console.load_state(buffer) {
            return 0;
        }
        for _ in 0..frames {
            console.run_frame();
            nostyra_core_kit::Machine::audio(console).clear();
        }
        if console.save_state(buffer) {
            buffer.len()
        } else {
            0
        }
    })
}
