//! Checks saved states with a real disc: `states <file> <field> <fields after>`. A state
//! from the middle of a run is loaded into a new machine with translated code and into one
//! without; after some fields all three must be the same to the last byte. With `GPU=<scale>`
//! the pictures after the state are compared as well, in the same renderer and in a new one.

use std::path::Path;
use std::time::Instant;

use nostyra_core_kit::SavedState;
use nostyra_gamecube_libretro::card::Card;
use nostyra_gamecube_libretro::console::Console;
use nostyra_gamecube_libretro::disc::Disc;
use nostyra_gamecube_libretro::gpu::Gpu;

fn start(path: &str, translate: bool) -> Result<Console, String> {
    let mut console = Console::new();
    console.start_disc(Disc::open(Path::new(path)).map_err(|e| e.to_string())?)?;
    // As with a renderer: copies of the picture leave their marks in memory.
    console.gx.recorder.on = true;
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
    if translate {
        console.jit = nostyra_gamecube_libretro::jit::Jit::of(console.hw.model).map(Box::new);
    }
    #[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", unix))))]
    let _ = translate;
    Ok(console)
}

fn run(console: &mut Console, fields: u64) {
    for _ in 0..fields {
        console.run_field();
        console.gx.take_scene();
    }
}

fn save(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// Runs with a renderer and keeps every picture shown.
fn watch(console: &mut Console, gpu: &mut Gpu, fields: u64) -> Vec<Vec<u8>> {
    let mut shown = Vec::new();
    for _ in 0..fields {
        console.run_field();
        let scene = console.gx.take_scene();
        gpu.draw(&scene);
        if scene.shows() {
            shown.extend(gpu.read_shown());
        }
    }
    shown
}

/// The share of colour values that differ by more than a rounding, and the largest step.
fn difference(a: &[u8], b: &[u8]) -> (f64, u8) {
    let steps = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
    let far = steps.clone().filter(|step| *step > 2).count();
    (
        far as f64 * 100.0 / a.len().max(1) as f64,
        steps.max().unwrap_or(0),
    )
}

fn pictures(path: &str, scale: u32, field: u64, after: u64) -> Result<(), String> {
    let mut first = start(path, true)?;
    let mut gpu = Gpu::new(scale)?;
    for _ in 0..field {
        first.run_field();
        gpu.draw(&first.gx.take_scene());
    }
    let state = save(&mut first);
    let clock = Instant::now();
    let kept = gpu.pictures(&first.gx.recorder.copy_places());
    println!("copies: {} bytes in {:.1?}", kept.len(), clock.elapsed());
    let wanted = watch(&mut first, &mut gpu, after);
    let mut second = start(path, true)?;
    let mut new = Gpu::new(scale)?;
    let mut bare = start(path, true)?;
    let mut without = Gpu::new(scale)?;
    for (name, console, gpu, kept) in [
        ("the same renderer", &mut first, &mut gpu, &kept[..]),
        ("a new renderer", &mut second, &mut new, &kept[..]),
        ("without the copies", &mut bare, &mut without, &[]),
    ] {
        if !console.load_state(&state) {
            return Err("the state was refused".into());
        }
        gpu.restore(kept);
        let shown = watch(console, gpu, after);
        let off: Vec<_> = shown
            .iter()
            .zip(&wanted)
            .map(|(a, b)| difference(a, b))
            .enumerate()
            .filter(|(_, (share, _))| *share > 0.0)
            .collect();
        println!(
            "{name}: {} pictures of {}, {} differ (number, (% of values, largest step)): {:.2?}",
            shown.len(),
            wanted.len(),
            off.len(),
            &off[..off.len().min(6)]
        );
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("which file?")?;
    let mut number = || arguments.next().and_then(|n| n.parse::<u64>().ok());
    let (field, after) = (number().unwrap_or(600), number().unwrap_or(120));
    if let Some(scale) = std::env::var("GPU").ok().and_then(|s| s.parse().ok()) {
        return pictures(&path, scale, field, after);
    }
    let mut first = start(&path, true)?;
    first.exi.cards[0] = Some(Card::formatted(0, false));
    run(&mut first, field);
    let clock = Instant::now();
    let state = save(&mut first);
    let saving = clock.elapsed();
    run(&mut first, after);
    let end = save(&mut first);
    for translate in [true, false] {
        let mut other = start(&path, translate)?;
        run(&mut other, 5);
        let clock = Instant::now();
        if !other.load_state(&state) {
            return Err("the state was refused".into());
        }
        let loading = clock.elapsed();
        if save(&mut other) != state {
            return Err("the state changed on its way".into());
        }
        run(&mut other, after);
        let same = save(&mut other) == end;
        println!(
            "translated {translate}: {} bytes, saved in {saving:.1?}, loaded in {loading:.1?}, the same after {after} fields: {same}",
            state.len()
        );
        if !same {
            let other = save(&mut other);
            let at = other.iter().zip(&end).position(|(a, b)| a != b);
            return Err(format!("first difference at {at:?}"));
        }
    }
    Ok(())
}
