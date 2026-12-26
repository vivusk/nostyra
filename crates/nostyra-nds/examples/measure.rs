//! The speed with one thread and with two, from chosen points of a game on, every picture
//! drawn and with sound:
//! `cargo run --release -p nostyra-nds --example measure -- <rom> <frames> <point>...`.
//! A point is a number of frames since the start, or the file of a save state.

use std::error::Error;
use std::time::Instant;

use nostyra_core_kit::{Content, Input, Machine, Outputs, SavedState, Startup};
use nostyra_nds_libretro::console::Console;

const PASSES: usize = 3;
const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

fn start(rom: &[u8], thread: &str) -> Result<Console, String> {
    <Console as Machine>::start(&Startup {
        content: Content {
            data: rom,
            path: None,
        },
        firmware: &|_| None,
        option: &|_| Some(thread.to_owned()),
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, frames, points @ ..] = &args[..] else {
        return Err("usage: measure <rom> <frames> <frame or state>...".into());
    };
    let rom = std::fs::read(path)?;
    let frames: u32 = frames.parse()?;
    let mut consoles = [start(&rom, "disabled")?, start(&rom, "enabled")?];
    for point in points {
        let state = if let Ok(first) = point.parse::<u32>() {
            let mut console = start(&rom, "enabled")?;
            for _ in 0..first {
                console.step(&Input::NONE, ALL);
            }
            let mut state = vec![0; console.state_size()];
            console.save_state(&mut state);
            state
        } else {
            std::fs::read(point)?
        };
        // Milliseconds per frame: of the best pass, and the slowest frame in it.
        let mut best = [[f64::MAX; 2]; 2];
        // In turns, so that both get a warm processor.
        for _ in 0..PASSES {
            for (console, best) in consoles.iter_mut().zip(&mut best) {
                if !console.load_state(&state) {
                    return Err(format!("{point} is not a state of this game").into());
                }
                let (mut all, mut slowest) = (0.0, 0.0_f64);
                for _ in 0..frames {
                    let start = Instant::now();
                    console.step(&Input::NONE, ALL);
                    let time = start.elapsed().as_secs_f64() * 1000.0;
                    all += time;
                    slowest = slowest.max(time);
                }
                let mean = all / f64::from(frames);
                if mean < best[0] {
                    *best = [mean, slowest];
                }
            }
        }
        let name = point.rsplit('/').next().unwrap_or(point);
        let [one, two] = best.map(|[mean, slowest]| {
            let fps = 1000.0 / mean;
            format!("{mean:6.2} ms {fps:4.0} fps, slowest {slowest:6.2} ms")
        });
        println!("{name:<12} one thread {one} | two {two}");
    }
    Ok(())
}
