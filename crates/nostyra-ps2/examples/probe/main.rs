//! Programs of our own that try single things, for comparing with another console: shapes
//! and textures on the screen, and what the picture decoder makes of data.
//!
//! `probe <elf to write> [out=picture.png] [memory=file for the results] [screen=…]`

#[path = "../common/mod.rs"]
#[allow(dead_code)]
mod common;
mod decoder;
#[path = "../heavy/program.rs"]
#[allow(dead_code)]
mod program;
mod shapes;

use nostyra_ps2_libretro::console::Console;
use nostyra_ps2_libretro::gs::gpu::Gpu;
use nostyra_ps2_libretro::gs::memory::Pages;
use nostyra_ps2_libretro::gs::scene::Scene;
use nostyra_ps2_libretro::gs::Chip;
use program::{i, r, shift};
use std::sync::{Arc, Mutex, PoisonError};

const PROGRAM: u32 = 0x10_0000;
const ORDERS: u32 = 0x20_0000;
/// Where the decoder's results go.
pub const RESULTS: u32 = 0x100_0000;
pub const RESULT_BYTES: usize = 0x8_0000;

/// What the program does, one after the other.
#[derive(Clone, Copy)]
pub enum Order {
    /// Writes a word.
    Set(u32, u32),
    /// Waits until these bits of a word have this value.
    Wait(u32, u32, u32),
    /// Keeps a word in memory: from, to.
    Keep(u32, u32),
}

/// Data and orders of one probe.
#[derive(Default)]
pub struct Probe {
    pub data: Vec<(u32, Vec<u32>)>,
    pub orders: Vec<Order>,
}

impl Probe {
    /// Sends data with a DMA channel and waits for its end.
    pub fn send(&mut self, channel: u32, at: u32, words: &[u32], mode: u32) {
        self.start(channel, at, words.len() as u32 / 4, mode);
        self.data.push((at, words.to_vec()));
    }

    pub fn start(&mut self, channel: u32, at: u32, quads: u32, mode: u32) {
        self.orders.extend([
            Order::Set(channel + 0x10, at),
            Order::Set(channel + 0x20, quads),
            Order::Set(channel, mode),
        ]);
    }
}

/// A small program that follows the orders, then waits for ever.
fn build(probe: &Probe, screen: &program::Screen) -> (Vec<(u32, Vec<u32>)>, u32) {
    let mut code = Vec::new();
    program::set_up(&mut code, screen);
    let (list, kind, a, b, c, value) = (16, 8, 9, 10, 11, 12);
    code.push(i(15, list, 0, (ORDERS >> 16) as i32));
    let next = code.len();
    code.extend([
        i(35, kind, list, 0),
        i(35, a, list, 4),
        i(35, b, list, 8),
        i(35, c, list, 12),
        i(9, list, list, 16),
    ]);
    // Each kind skips to its own part by eight instructions times its number.
    let here = PROGRAM + (code.len() as u32 + 6) * 4;
    code.extend([
        shift(0, kind, kind, 5),
        i(15, value, 0, (here >> 16) as i32),
        i(13, value, value, here as u16 as i16 as i32),
        r(33, value, value, kind),
        r(8, 0, value, 0),
        0,
    ]);
    let back = |code: &Vec<u32>, goal: usize| goal as i32 - code.len() as i32 - 1;
    let mut part = |instructions: &[u32]| {
        let end = code.len() + 8;
        code.extend(instructions);
        let distance = back(&code, next);
        code.push(i(4, 0, 0, distance));
        code.resize(end, 0);
    };
    part(&[i(43, b, a, 0)]);
    part(&[
        i(35, value, a, 0),
        r(36, value, value, b),
        i(5, c, value, -3),
        0,
    ]);
    part(&[i(35, value, a, 0), 0, i(43, value, b, 0)]);
    // The end: a loop with nothing in it.
    code.extend([i(4, 0, 0, -1), 0]);

    let mut orders = Vec::new();
    for order in &probe.orders {
        orders.extend(match *order {
            Order::Set(at, value) => [0, at, value, 0],
            Order::Wait(at, bits, value) => [1, at, bits, value],
            Order::Keep(from, to) => [2, from, to, 0],
        });
    }
    orders.extend([3, 0, 0, 0]);
    let mut parts = vec![(PROGRAM, code), (ORDERS, orders)];
    parts.extend(probe.data.iter().cloned());
    (parts, PROGRAM)
}

struct Shared(Arc<Mutex<Gpu>>);

impl Shared {
    fn gpu(&self) -> std::sync::MutexGuard<'_, Gpu> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Chip for Shared {
    fn draw(&mut self, scene: Scene) {
        self.gpu().draw(scene);
    }
    fn read(&mut self, pages: &Pages) -> Option<Vec<u8>> {
        self.gpu().read(pages)
    }
    fn ask(&mut self, pages: &Pages) {
        self.gpu().ask(pages);
    }
    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        self.gpu().answer()
    }
}

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| arguments.iter().find_map(|a| a.strip_prefix(name));
    let mut screen = program::USUAL;
    // interlaced,mode,whole,first left,top,zoom across,down,width,height[,the second's top]
    if let Some(text) = option("screen=") {
        let numbers: Vec<u64> = text.split(',').filter_map(|n| n.parse().ok()).collect();
        let [a, b, c, left, top, across, down, width, height, ..] = numbers[..] else {
            return Err("nine numbers, please".into());
        };
        let display = |top: u64| {
            let size = (width * across - 1) << 32 | (height * down - 1) << 44;
            left | top << 12 | (across - 1) << 23 | (down - 1) << 27 | size
        };
        screen = program::Screen {
            interlaced: a as i32,
            mode: b as i32,
            whole: c as i32,
            display: display(top),
            second: numbers.get(9).map(|top| display(*top)),
        };
    }
    let mut probe = Probe::default();
    shapes::add(&mut probe);
    decoder::add(&mut probe);
    let (parts, entry) = build(&probe, &screen);
    let file = program::file(&parts, entry);
    let path = arguments.first().ok_or("where does the program go?")?;
    std::fs::write(path, &file).map_err(|e| e.to_string())?;

    let gpu = Arc::new(Mutex::new(Gpu::new()?));
    let mut console = Console::new();
    console.gs.chip = Some(Box::new(Shared(gpu.clone())));
    let entry = console.load_program_file(&file)?;
    console.start_program(entry, 0, Vec::new());
    for _ in 0..30 {
        console.run_field();
    }
    for note in &console.notes {
        println!("  {note}");
    }
    if let Some(path) = option("memory=") {
        let results = &console.memory[RESULTS as usize..][..RESULT_BYTES];
        std::fs::write(path, results).map_err(|e| e.to_string())?;
    }
    if let Some(path) = option("out=") {
        let gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(picture) = gpu.read_shown() {
            println!("shown {:?}, halted {}", gpu.shown_size, console.halted);
            common::save_png(std::path::Path::new(path), gpu.shown_size, &picture)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
