//! The core as a plain WebAssembly module, for speed measurements in Node and to compare
//! its states with those of the native build.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

use std::cell::RefCell;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_n64_libretro::console::Console;

#[derive(Default)]
struct Harness {
    console: Option<Console>,
    /// Files on their way in and out.
    buffer: Vec<u8>,
}

thread_local! {
    static HARNESS: RefCell<Harness> = RefCell::default();
}

#[cfg(all(feature = "profile", target_arch = "wasm32"))]
fn seconds() -> f64 {
    #[link(wasm_import_module = "bench")]
    unsafe extern "C" {
        safe fn seconds() -> f64;
    }
    seconds()
}
#[cfg(not(all(feature = "profile", target_arch = "wasm32")))]
fn seconds() -> f64 {
    0.0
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
        harness.console = Console::new(&harness.buffer);
        harness.console.is_some()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn run(frames: u32) {
    HARNESS.with_borrow_mut(|harness| {
        let Some(console) = &mut harness.console else {
            return;
        };
        console.profile = Default::default();
        console.profile.clock = Some(seconds);
        for _ in 0..frames {
            let outputs = Outputs {
                video: true,
                audio: true,
            };
            console.run_frame(&Input::NONE, outputs);
            console.audio().clear();
        }
    });
}

/// Seconds that a unit took in the last `run`.
#[unsafe(no_mangle)]
pub extern "C" fn time_of(unit: usize) -> f64 {
    HARNESS.with_borrow(|harness| {
        let console = harness.console.as_ref();
        console.map_or(0.0, |console| console.profile.seconds[unit])
    })
}

/// Leaves the state in the buffer and returns its size. `buffer_address` says where.
#[unsafe(no_mangle)]
pub extern "C" fn save() -> usize {
    HARNESS.with_borrow_mut(|harness| {
        let Some(console) = &mut harness.console else {
            return 0;
        };
        harness.buffer = vec![0; console.state_size()];
        console.save_state(&mut harness.buffer);
        harness.buffer.len()
    })
}

/// Goes on with the state in the buffer. `start` comes first.
#[unsafe(no_mangle)]
pub extern "C" fn load() -> bool {
    HARNESS.with_borrow_mut(|harness| match &mut harness.console {
        Some(console) => console.load_state(&harness.buffer),
        None => false,
    })
}

/// The bits of the FPU, see `fpu_check`.
#[unsafe(no_mangle)]
pub extern "C" fn fpu_digest() -> u64 {
    nostyra_n64_libretro::fpu_check::digest()
}

#[unsafe(no_mangle)]
pub extern "C" fn buffer_address() -> *const u8 {
    HARNESS.with_borrow(|harness| harness.buffer.as_ptr())
}
