//! The core as a plain WebAssembly module, for Node: to measure its speed, and to compare
//! the states that come out with those of the native build.

// Exported functions need a fixed name, and that counts as unsafe.
#![allow(unsafe_code)]

#[path = "../tests/random/mod.rs"]
#[allow(dead_code)]
mod random;

#[path = "../tests/h264/mod.rs"]
#[allow(dead_code)]
mod streams;

#[path = "../tests/atrac3/mod.rs"]
mod pieces;

#[path = "../tests/atrac3plus/mod.rs"]
mod plus_pieces;

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;

use content_file_source::{with_source, ContentFile, ContentFileSource, PagedFile, ReadAt};
use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_psp_libretro::atrac3::{Decoder as MusicDecoder, Format, SAMPLES};
use nostyra_psp_libretro::atrac3plus::{Decoder as PlusDecoder, SAMPLES as PLUS_SAMPLES};
use nostyra_psp_libretro::console::Console;
use nostyra_psp_libretro::costs::Costs;
use nostyra_psp_libretro::h264::{Decoder, Picture};

struct Harness {
    console: Option<Console>,
    before: Costs,
    /// Files on their way in and out.
    buffer: Vec<u8>,
}

thread_local! {
    static HARNESS: RefCell<Harness> = RefCell::new(Harness {
        console: None,
        before: Costs::default(),
        buffer: Vec::new(),
    });
}

#[cfg(target_family = "wasm")]
mod host {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        /// Milliseconds.
        safe fn now() -> f64;
        /// Copies a piece of the game's file. False if that fails.
        fn read(at: f64, into: *mut u8, size: usize) -> bool;
    }

    pub fn clock() -> f64 {
        now()
    }

    pub fn fill(at: u64, into: &mut [u8]) -> bool {
        // SAFETY: the host writes at most `size` bytes, and there is room for them.
        unsafe { read(at as f64, into.as_mut_ptr(), into.len()) }
    }
}

#[cfg(not(target_family = "wasm"))]
mod host {
    pub fn clock() -> f64 {
        0.0
    }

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

fn with<T: Default>(what: impl FnOnce(&mut Console, &mut Vec<u8>) -> T) -> T {
    HARNESS.with_borrow_mut(|harness| {
        let Harness {
            console, buffer, ..
        } = harness;
        console
            .as_mut()
            .map_or_else(T::default, |console| what(console, buffer))
    })
}

/// How many of the small films end as with another decoder.
#[unsafe(no_mangle)]
pub extern "C" fn right_films() -> usize {
    let films = streams::STREAMS.into_iter();
    let is_right =
        |&(stream, count, sum): &(&[u8], usize, u64)| streams::run(stream, |_| {}) == (count, sum);
    films.filter(is_right).count()
}

/// How many of the small pieces of music end as on other computers.
#[unsafe(no_mangle)]
pub extern "C" fn right_music() -> usize {
    let pieces = pieces::PIECES.into_iter();
    let pieces = pieces.filter(|&(file, _, format, hash)| pieces::decode(file, format).1 == hash);
    let plus = plus_pieces::PIECES.into_iter();
    pieces.count() + plus.filter(|piece| piece.decode().1 == piece.hash).count()
}

/// Decodes the film in the buffer, and gives the sum of its pictures.
#[unsafe(no_mangle)]
pub extern "C" fn film() -> u64 {
    let stream = HARNESS.with_borrow_mut(|harness| std::mem::take(&mut harness.buffer));
    streams::run(&stream, |_| {}).1
}

/// Makes room for `size` bytes and returns where they go.
#[unsafe(no_mangle)]
pub extern "C" fn buffer(size: usize) -> *mut u8 {
    HARNESS.with_borrow_mut(|harness| {
        harness.buffer = vec![0; size];
        harness.buffer.as_mut_ptr()
    })
}

/// Starts the game, whose file has so many bytes. Its name is in the buffer.
#[unsafe(no_mangle)]
pub extern "C" fn start(size: f64) -> bool {
    HARNESS.with_borrow_mut(|harness| {
        let name = String::from_utf8_lossy(&harness.buffer).into_owned();
        let game = Rc::new(Game { size: size as u64 });
        let console = with_source(game, || Console::open(Path::new(&name)));
        harness.console = console.ok();
        if let Some(console) = &mut harness.console {
            console.set_clock(host::clock);
        }
        harness.console.is_some()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn run(frames: u32, video: bool) {
    with(|console, _| {
        for _ in 0..frames {
            console.step(&Input::NONE, Outputs { video, audio: true });
        }
    });
}

/// Milliseconds since `forget`: for lists, vertices, dots, and for showing the picture.
#[unsafe(no_mangle)]
pub extern "C" fn cost(unit: usize) -> f64 {
    HARNESS.with_borrow(|harness| {
        let Some(console) = &harness.console else {
            return 0.0;
        };
        let costs = console.costs().minus(&harness.before);
        let work = &costs.work;
        [costs.lists, work.vertex_time, work.dot_time, costs.show][unit % 4]
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn forget() {
    HARNESS.with_borrow_mut(|harness| {
        if let Some(console) = &harness.console {
            harness.before = console.costs();
        }
    });
}

/// Puts the state into the buffer and returns its size.
#[unsafe(no_mangle)]
pub extern "C" fn save() -> usize {
    with(|console, buffer| {
        *buffer = random::state(console);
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
    with(|console, buffer| console.load_state(buffer))
}

/// What a random program or picture leaves behind: see tests/random.
#[unsafe(no_mangle)]
pub extern "C" fn random_result(seed: u32) -> u64 {
    random::result(seed, 0)
}

/// A number for the state in the buffer, as `measure` gives it.
#[unsafe(no_mangle)]
pub extern "C" fn saved_hash() -> u64 {
    HARNESS.with_borrow(|harness| {
        let bytes = harness.buffer.iter();
        bytes.fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        })
    })
}
