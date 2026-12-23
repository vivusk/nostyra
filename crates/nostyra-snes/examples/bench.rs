//! Core throughput without a window: `bench <rom> [warm-up frames] [measured frames]`.
//! Presses Start and A in turn to get past title screens. `--dump <file.ppm>` writes the
//! last picture.

use nostyra_snes_libretro::{cartridge::Cartridge, console::Console, ppu::MAX_WIDTH};
use std::time::Instant;

const PASSES: usize = 3;

fn pads(frame: usize) -> [u16; 2] {
    let start = if frame % 120 < 6 { 0x1000 } else { 0 };
    let a = if (60..66).contains(&(frame % 120)) {
        0x0080
    } else {
        0
    };
    [start | a, 0]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let rom = std::fs::read(
        args.first()
            .ok_or("usage: bench <rom> [warm-up] [frames]")?,
    )?;
    let (warm_up, frames) = (number(1, 3000), number(2, 2000));
    let mut console = Console::new(&Cartridge::parse(&rom, |_| None)?);
    for frame in 0..warm_up {
        console.run_frame(pads(frame), true);
        console.audio().clear();
    }
    let mut state = vec![0; console.state_size()];
    console.save_state(&mut state);
    for (name, render) in [("video+audio", true), ("frame skip", false)] {
        let mut best = f64::MAX;
        for _ in 0..PASSES {
            console.load_state(&state);
            let start = Instant::now();
            for frame in warm_up..warm_up + frames {
                console.run_frame(pads(frame), render);
                console.audio().clear();
            }
            best = best.min(start.elapsed().as_secs_f64());
        }
        let fps = frames as f64 / best;
        println!("  {name:<12} {fps:>7.0} fps  {:.3} ms/frame", 1000.0 / fps);
    }
    if let Some(at) = args.iter().position(|a| a == "--dump") {
        console.run_frame([0; 2], true);
        let (pixels, width, height) = console.picture();
        let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
        for row in pixels.chunks(MAX_WIDTH).take(height) {
            for pixel in &row[..width] {
                ppm.extend_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        std::fs::write(args.get(at + 1).ok_or("--dump needs a file")?, ppm)?;
    }
    Ok(())
}
