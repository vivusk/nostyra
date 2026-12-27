//! A program of our own that keeps every part of the console busy, and how long that
//! takes: the main processor mixes matrices, single numbers, integers and copies; the
//! second vector unit moves, lights and projects every corner; the graphics chip draws
//! small textured triangles, some of them see-through.
//!
//! `heavy [objects=30000] [triangles=40000] [layers=0] [fields=120] [out=picture.png] [interpreted]
//! [no-gpu] [wait]`: `wait` waits for the graphics card after every field, so that the
//! difference is what it needed. `elf=file` keeps the program for another console.

#[path = "../common/mod.rs"]
mod common;
mod program;
mod scene;

use nostyra_ps2_libretro::console::{Console, Way};
use nostyra_ps2_libretro::gs::gpu::Gpu;
use nostyra_ps2_libretro::gs::scene::Scene;
use nostyra_ps2_libretro::gs::{memory::Pages, Chip};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The graphics card, and how many pictures are still to be told about.
struct Shared(Arc<Mutex<Gpu>>, u32);

impl Shared {
    fn gpu(&self) -> std::sync::MutexGuard<'_, Gpu> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Chip for Shared {
    fn draw(&mut self, scene: Scene) {
        if self.1 > 0 {
            self.1 -= 1;
            common::tell(&scene);
        }
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .draw(scene);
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

/// Mean, the 99th of a hundred, and the longest.
fn show(name: &str, times: &mut [f64]) {
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let p99 = times[(times.len() * 99 / 100).min(times.len() - 1)];
    println!("{name}: mean {mean:.2} ms, p99 {p99:.2} ms");
}

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let begins = format!("{name}=");
        arguments
            .iter()
            .find_map(|a| a.strip_prefix(&begins).map(str::to_string))
    };
    let has = |name: &str| arguments.iter().any(|a| a == name);
    let number =
        |name: &str, usual: u32| option(name).map_or(usual, |text| text.parse().unwrap_or(usual));
    let fields = number("fields", 120);

    let mut console = Console::new();
    if !has("interpreted") {
        console.way = Way::Translated;
    }
    let gpu = if has("no-gpu") {
        None
    } else {
        let gpu = Arc::new(Mutex::new(Gpu::new()?));
        console.gs.chip = Some(Box::new(Shared(gpu.clone(), number("tell", 0))));
        Some(gpu)
    };
    let (mut parts, entry) = program::build(number("objects", 30_000), scene::LIST);
    parts.push((
        scene::LIST,
        scene::build(number("triangles", 40_000), number("layers", 0)),
    ));
    let file = program::file(&parts, entry);
    if let Some(path) = option("elf") {
        std::fs::write(path, &file).map_err(|e| e.to_string())?;
    }
    let entry = console.load_program_file(&file)?;
    console.start_program(entry, 0, Vec::new());

    let (mut all, mut waits) = (Vec::new(), Vec::new());
    let mut unit = 0.0;
    let mut before = console.counts;
    for field in 0..fields + 20 {
        if field == 20 {
            // Everything is translated and every buffer has its size.
            before = console.counts;
            unit = console.counts.vu1_time;
            all.clear();
            waits.clear();
        }
        let begun = Instant::now();
        console.run_field();
        let handed = begun.elapsed().as_secs_f64();
        if let (true, Some(gpu)) = (has("wait"), &gpu) {
            gpu.lock().unwrap_or_else(PoisonError::into_inner).wait();
            waits.push((begun.elapsed().as_secs_f64() - handed) * 1000.0);
        }
        all.push(handed * 1000.0);
    }
    let n = f64::from(fields);
    show("processor", &mut all);
    if !waits.is_empty() {
        show("then waiting for the graphics card", &mut waits);
    }
    let (now, was) = (console.counts, before);
    println!(
        "of it vector unit 1 with its packets: {:.2} ms; main processor busy {:.0} %, \
         vector unit 1 {:.0} % in {:.0} runs, {:.0} triangles a field",
        (now.vu1_time - unit) * 1000.0 / n,
        (now.busy - was.busy) as f64 / n / 49_207.0,
        (now.vu1_cycles - was.vu1_cycles) as f64 / n / 49_207.0,
        (now.vu1_runs - was.vu1_runs) as f64 / n,
        console.gs.counts.triangles as f64 / f64::from(fields + 20),
    );
    for note in &console.notes {
        println!("  {note}");
    }
    let sum = console
        .memory
        .as_chunks::<8>()
        .0
        .iter()
        .fold(0u64, |sum, b| {
            let word = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            (sum.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        });
    println!("main memory's sum {sum:016X}, registers {:016X}", {
        let r = &console.cpu.gpr;
        r.iter().fold(0u64, |sum, q| {
            (sum.rotate_left(7) ^ q.0[0]).wrapping_add(q.0[1])
        })
    });
    if let (Some(path), Some(gpu)) = (option("out"), &gpu) {
        let gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(picture) = gpu.read_shown() {
            common::save_png(std::path::Path::new(&path), gpu.shown_size, &picture)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
