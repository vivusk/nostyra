//! The core as a plain WebAssembly module, for Node: to measure its speed, and to compare
//! the states that come out with those of the native build. Nothing is drawn.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;

use content_file_source::{with_source, ContentFile, ContentFileSource, PagedFile, ReadAt};
use nostyra_ps2_libretro::console::{Console, Way};

#[derive(Default)]
struct Harness {
    console: Option<Console>,
    /// Files on their way in and out.
    buffer: Vec<u8>,
    sound: Vec<i16>,
}

thread_local! {
    static HARNESS: RefCell<Harness> = RefCell::default();
}

#[cfg(target_family = "wasm")]
mod host {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        /// Copies a piece of the game's file. False if that fails.
        fn read(at: f64, into: *mut u8, size: usize) -> bool;
    }

    pub fn fill(at: u64, into: &mut [u8]) -> bool {
        // SAFETY: the host writes at most `size` bytes, and there is room for them.
        unsafe { read(at as f64, into.as_mut_ptr(), into.len()) }
    }
}

#[cfg(not(target_family = "wasm"))]
mod host {
    pub fn fill(_: u64, _: &mut [u8]) -> bool {
        false
    }
}

/// The only file that there is. It stays outside, and pieces of it come when they are needed.
struct Game {
    size: u64,
}

struct Reader;

impl ReadAt for Reader {
    fn read_at(&mut self, offset: u64, size: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        if host::fill(offset, &mut bytes) {
            Ok(bytes)
        } else {
            Err(io::Error::other("the file cannot be read"))
        }
    }
}

impl ContentFileSource for Game {
    fn open(&self, _: &Path) -> io::Result<ContentFile> {
        Ok(Box::new(PagedFile::new(Reader, self.size)))
    }

    fn len(&self, _: &Path) -> io::Result<u64> {
        Ok(self.size)
    }

    fn is_file(&self, _: &Path) -> bool {
        true
    }
}

fn with<T: Default>(what: impl FnOnce(&mut Console, &mut Vec<u8>, &mut Vec<i16>) -> T) -> T {
    HARNESS.with_borrow_mut(|harness| {
        let Harness {
            console,
            buffer,
            sound,
        } = harness;
        console
            .as_mut()
            .map_or_else(T::default, |console| what(console, buffer, sound))
    })
}

/// Makes room for `size` bytes and returns where they go.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(size: usize) -> *mut u8 {
    HARNESS.with_borrow_mut(|harness| {
        harness.buffer = vec![0; size];
        harness.buffer.as_mut_ptr()
    })
}

/// Starts the disc, whose file has so many bytes. Its name is in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn start(size: f64) -> bool {
    HARNESS.with_borrow_mut(|harness| {
        let name = String::from_utf8_lossy(&harness.buffer).into_owned();
        let game = Rc::new(Game { size: size as u64 });
        let mut console = Console::new();
        let started = with_source(game, || console.open(Path::new(&name)));
        console.side.insert_card(0, None);
        harness.console = started.ok().map(|_| console);
        harness.console.is_some()
    })
}

/// Puts the memory card in the buffer into the console.
#[unsafe(no_mangle)]
pub extern "C" fn card() {
    with(|console, buffer, _| console.side.insert_card(0, Some(std::mem::take(buffer))));
}

/// Whether code is translated, or only interpreted.
#[unsafe(no_mangle)]
pub extern "C" fn translate(on: bool) {
    with(|console, _, _| {
        console.way = if on {
            Way::Translated
        } else {
            Way::Interpreter
        };
    });
}

/// What the translators did, that of the main processor first: blocks, instructions,
/// bytes, blocks that were dropped, and how often everything was.
#[unsafe(no_mangle)]
pub extern "C" fn work(which: u32) -> f64 {
    with(|console, _, _| {
        let all = [console.jit.work(), console.jit.unit_work()];
        let all = all.map(|w| [w.blocks, w.instructions, w.written, w.dropped, w.cleared]);
        all.concat().get(which as usize).copied().unwrap_or(0) as f64
    })
}

/// Fields since the console started.
#[unsafe(no_mangle)]
pub extern "C" fn fields() -> f64 {
    with(|console, _, _| console.fields as f64)
}

/// Runs a field with these buttons held. Its sound comes behind that of the fields before.
#[unsafe(no_mangle)]
pub extern "C" fn run(buttons: u32) {
    with(|console, _, sound| {
        console.side.held[0].buttons = !(buttons as u16);
        console.run_field();
        sound.append(&mut console.take_sound());
    });
}

/// Puts the sound of all fields so far into the buffer and returns its size in bytes.
#[unsafe(no_mangle)]
pub extern "C" fn sound() -> usize {
    with(|_, buffer, sound| {
        *buffer = sound.iter().flat_map(|s| s.to_le_bytes()).collect();
        buffer.len()
    })
}

/// Puts the state into the buffer and returns its size.
#[unsafe(no_mangle)]
pub extern "C" fn save() -> usize {
    with(|console, buffer, _| {
        *buffer = vec![0; console.state_size()];
        console.save_state(buffer);
        buffer.len()
    })
}

/// Where the buffer is.
#[unsafe(no_mangle)]
pub extern "C" fn saved() -> *const u8 {
    HARNESS.with_borrow(|harness| harness.buffer.as_ptr())
}

/// Loads the state in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn load() -> bool {
    with(|console, buffer, _| console.load_state(buffer))
}
