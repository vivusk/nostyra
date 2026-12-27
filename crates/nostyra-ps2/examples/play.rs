//! Runs a disc or a program without a window and says what happened.
//!
//! `play <file> [press=field:buttons,...] [fields=600] [every=60] [out=folder] [translated] [no-gpu] [never-waits]
//! [dump=file for main memory] [side=file for the other computer's] [state]
//! [interpret=field from which on nothing is translated] [card=file for the memory card] [sound=file.wav] [clock: this computer's time] [measure=field from which on every part is timed]
//! [after=field before which there are no pictures] [scene=field to list what is drawn in it, with at=x,y only there]`

mod common;

use nostyra_ps2_libretro::console::{Console, Way};
use nostyra_ps2_libretro::gs::gpu::Gpu;
use nostyra_ps2_libretro::gs::scene::Scene;
use nostyra_ps2_libretro::gs::{memory::Pages, Chip};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The graphics card, the seconds it took, and how many pages the program has wanted back
/// in this field, each time that it did.
type Card = (Gpu, f64, Vec<u32>);

fn count(pages: &Pages) -> u32 {
    (0..512).map(|page| u32::from(pages.has(page))).sum()
}

/// The console owns its graphics card; this keeps a hand on it.
struct Shared(
    Arc<Mutex<Card>>,
    Arc<std::sync::atomic::AtomicBool>,
    Option<(i32, i32)>,
);

impl Shared {
    fn gpu(&self) -> std::sync::MutexGuard<'_, Card> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Chip for Shared {
    fn draw(&mut self, scene: Scene) {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            match self.2 {
                Some((x, y)) => common::tell_at(&scene, x, y),
                None => common::tell(&scene),
            }
        }
        let begun = Instant::now();
        let mut gpu = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        gpu.0.draw(scene);
        gpu.1 += begun.elapsed().as_secs_f64();
    }
    fn read(&mut self, pages: &Pages) -> Option<Vec<u8>> {
        let mut gpu = self.gpu();
        gpu.2.push(count(pages));
        gpu.0.read(pages)
    }
    fn ask(&mut self, pages: &Pages) {
        self.gpu().0.ask(pages);
    }
    fn forget(&mut self) {
        self.gpu().0.forget();
    }
    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        self.gpu().0.answer()
    }
}

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(arguments.first().ok_or("which file?")?);
    let option = |name: &str| {
        let begins = format!("{name}=");
        arguments
            .iter()
            .find_map(|a| a.strip_prefix(&begins).map(str::to_string))
    };
    let has = |name: &str| arguments.iter().any(|a| a == name);
    let number =
        |name: &str, usual: u64| option(name).map_or(usual, |text| text.parse().unwrap_or(usual));
    let (fields, every) = (number("fields", 600), number("every", 60).max(1));
    let out = option("out").map(PathBuf::from);

    let mut console = Console::new();
    let telling = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if has("translated") {
        console.way = Way::Translated;
    }
    let at = option("at").and_then(|text| {
        let (x, y) = text.split_once(',')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    });
    let gpu = if has("no-gpu") {
        None
    } else {
        let mut gpu = Gpu::new()?;
        gpu.waits = !has("never-waits");
        println!("{}", gpu.name);
        let gpu = Arc::new(Mutex::new((gpu, 0.0, Vec::new())));
        console.gs.chip = Some(Box::new(Shared(gpu.clone(), telling.clone(), at)));
        Some(gpu)
    };
    console.open(&path)?;
    if has("clock") {
        let time = nostyra_core_kit::utc_time().zip(nostyra_core_kit::local_time());
        let (greenwich, here) = time.ok_or("no clock")?;
        console.set_clock(greenwich, here);
    }
    let card = option("card").map(PathBuf::from);
    if let Some(card) = &card {
        if !console.side.insert_card(0, std::fs::read(card).ok()) {
            return Err("this is no memory card".into());
        }
    }
    // `measure=3000`: from field 3000 on every field is taken apart.
    let measured_from = number("measure", u64::MAX);
    let mut measured: Vec<[f64; 7]> = Vec::new();
    let mut counted = None;
    let mut times = Vec::new();
    let mut heard = Vec::new();
    let mut before = (console.counts, console.gs.counts);
    let mut side = (0.0, 0);
    let mut noted = 0;
    let mut last_drawing = 0.0;
    // `press=300:4000,360:0`: from field 300 on cross is held, from 360 on nothing.
    let presses: Vec<(u64, u16)> = option("press")
        .unwrap_or_default()
        .split(',')
        .filter_map(|part| {
            let (field, buttons) = part.split_once(':')?;
            Some((field.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?))
        })
        .collect();
    for field in 1..=fields {
        if let Some((_, buttons)) = presses.iter().rev().find(|(from, _)| *from <= field) {
            console.side.held[0].buttons = !buttons;
        }
        if field == measured_from {
            counted = Some(console.gs.counts);
        }
        if number("interpret", u64::MAX) == field {
            console.way = Way::Interpreter;
        }
        telling.store(
            number("scene", u64::MAX) == field,
            std::sync::atomic::Ordering::Relaxed,
        );
        let parts = |console: &Console| {
            let cost = gpu.as_ref().map(|gpu| {
                let gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
                (gpu.0.cost.sorting, gpu.0.cost.handing)
            });
            let (sorting, handing) = cost.unwrap_or_default();
            [
                console.counts.vu1_time,
                console.side.seconds,
                sorting,
                handing,
            ]
        };
        let earlier = parts(&console);
        let begun = Instant::now();
        console.run_field();
        let whole = begun.elapsed().as_secs_f64();
        times.push(whole * 1000.0);
        if field >= measured_from {
            let later = parts(&console);
            let begun = Instant::now();
            if let Some(gpu) = &gpu {
                gpu.lock().unwrap_or_else(PoisonError::into_inner).0.wait();
            }
            let waited = begun.elapsed().as_secs_f64();
            let [vu1, side, sorting, handing] = std::array::from_fn(|i| later[i] - earlier[i]);
            let rest = whole - vu1 - side - sorting - handing;
            measured.push([whole, rest, vu1, side, sorting, handing, waited]);
        }
        let wanted = gpu.as_ref().map(|gpu| {
            let mut gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut gpu.2)
        });
        if let Some(pages) = wanted.filter(|pages| !pages.is_empty()) {
            println!("  [{field}] pages wanted back from the graphics card: {pages:?}");
        }
        heard.extend(console.take_sound());
        for note in &console.notes[noted..] {
            println!("  [{field}] {note}");
        }
        noted = console.notes.len();
        if !console.said.is_empty() {
            let said = std::mem::take(&mut console.said);
            print!("  [{field}] says: {}", String::from_utf8_lossy(&said));
        }
        if field % every == 0 && field >= number("after", 0) || console.halted {
            let (c, g) = (console.counts, console.gs.counts);
            let n = every as f64;
            let recent = &times[times.len().saturating_sub(every as usize)..];
            let mean = recent.iter().sum::<f64>() / recent.len() as f64;
            let drawing = gpu.as_ref().map_or(0.0, |gpu| {
                gpu.lock().unwrap_or_else(PoisonError::into_inner).1
            });
            println!(
                "{field}: {mean:.2} ms (vu1 {:.2}, other computer {:.2} at {:.0}%, handing over {:.2}); ee {:.0}% vu0 {:.0} vu1 {:.0} \
                 cycles in {:.0} runs; {:.0} triangles {:.0} sprites {:.0} others {:.1} passes \
                 {:.1} uploads {:.0} KB {:.1} palettes; pc {:08X}",
                (c.vu1_time - before.0.vu1_time) * 1000.0 / n,
                (console.side.seconds - side.0) * 1000.0 / n,
                (console.side.busy - side.1) as f64 / n / 6_150.0,
                (drawing - last_drawing) * 1000.0 / n,
                (c.busy - before.0.busy) as f64 / n / 49_200.0,
                (c.vu0_cycles - before.0.vu0_cycles) as f64 / n,
                (c.vu1_cycles - before.0.vu1_cycles) as f64 / n,
                (c.vu1_runs - before.0.vu1_runs) as f64 / n,
                (g.triangles - before.1.triangles) as f64 / n,
                (g.sprites - before.1.sprites) as f64 / n,
                (g.others - before.1.others) as f64 / n,
                (g.passes - before.1.passes) as f64 / n,
                (g.uploads - before.1.uploads) as f64 / n,
                (g.upload_words - before.1.upload_words) as f64 / n / 256.0,
                (g.palettes - before.1.palettes) as f64 / n,
                console.cpu.pc,
            );
            before = (c, g);
            side = (console.side.seconds, console.side.busy);
            last_drawing = drawing;
            if let (Some(out), Some(gpu)) = (&out, &gpu) {
                let gpu = gpu.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(picture) = gpu.0.read_shown() {
                    let path = out.join(format!("{field:06}.png"));
                    common::save_png(&path, gpu.0.shown_size, &picture)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        if console.halted {
            break;
        }
    }
    if let (Some(path), true) = (&card, console.side.card_changed(0)) {
        let data = console.side.card(0).unwrap_or_default();
        std::fs::write(path, data).map_err(|e| e.to_string())?;
        println!("the card was written");
    }
    if let Some(before) = counted {
        common::tell_times(&measured);
        let (now, n) = (console.gs.counts, measured.len() as f64);
        println!(
            "a field: {:.0} triangles, {:.0} sprites, {:.0} thousand pixels",
            (now.triangles - before.triangles) as f64 / n,
            (now.sprites - before.sprites) as f64 / n,
            (now.pixels - before.pixels) as f64 / n / 1000.0,
        );
    }
    if let Some(path) = option("sound") {
        std::fs::write(path, common::wave(&heard)).map_err(|e| e.to_string())?;
    }
    if has("state") {
        println!("{}", console.situation());
    }
    if let Some(path) = option("dump") {
        std::fs::write(path, &console.memory).map_err(|e| e.to_string())?;
    }
    if let Some(path) = option("side") {
        std::fs::write(path, &console.side.memory).map_err(|e| e.to_string())?;
    }
    Ok(())
}
