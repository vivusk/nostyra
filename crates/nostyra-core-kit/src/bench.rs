//! Core throughput without a window or a frontend. A core's `examples/bench.rs` calls
//! [`run`]: `bench <rom> [warm-up frames] [measured frames] [--dump <file.ppm>]`.

use std::error::Error;
use std::time::Instant;

use crate::{Content, Input, Machine, Outputs, Startup};

const PASSES: usize = 3;
const START: u16 = 1 << 3;
const A: u16 = 1 << 8;

/// Presses Start and A in turn to get past title screens.
fn input(frame: usize) -> Input {
    let mut input = Input::NONE;
    input.pads[0] = match frame % 120 {
        0..6 => START,
        60..66 => A,
        _ => 0,
    };
    input
}

/// Prints the speed with every frame drawn and with frame skip, each the best of three
/// passes from the same state. `--dump` writes the last picture.
pub fn run<M: Machine>() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let path = args
        .first()
        .ok_or("usage: bench <rom> [warm-up] [frames] [--dump <file.ppm>]")?;
    let data = if M::LOADS_BY_PATH {
        Vec::new()
    } else {
        std::fs::read(path)?
    };
    let startup = Startup {
        content: Content {
            data: &data,
            path: Some(path),
        },
        firmware: &|_| None,
        option: &|_| None,
    };
    let (warm_up, frames) = (number(1, 3000), number(2, 2000));
    let mut machine =
        M::start(&startup).map_err(|reason| format!("this core cannot run the file. {reason}"))?;
    let step = |machine: &mut M, frame, video| {
        let outputs = Outputs { video, audio: true };
        machine.step(&input(frame), outputs);
        machine.audio().clear();
    };
    for frame in 0..warm_up {
        step(&mut machine, frame, true);
    }
    let mut state = vec![0; machine.state_size()];
    machine.save_state(&mut state);
    for (name, video) in [("video+audio", true), ("frame skip", false)] {
        let mut best = f64::MAX;
        for _ in 0..PASSES {
            machine.load_state(&state);
            let start = Instant::now();
            for frame in warm_up..warm_up + frames {
                step(&mut machine, frame, video);
            }
            best = best.min(start.elapsed().as_secs_f64());
        }
        let fps = frames as f64 / best;
        println!("  {name:<12} {fps:>7.0} fps  {:.3} ms/frame", 1000.0 / fps);
    }
    if let Some(at) = args.iter().position(|a| a == "--dump") {
        step(&mut machine, 10, true);
        let picture = machine.picture();
        let mut ppm = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
        for row in picture.pixels.chunks(picture.stride).take(picture.height) {
            for pixel in &row[..picture.width] {
                ppm.extend_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        std::fs::write(args.get(at + 1).ok_or("--dump needs a file")?, ppm)?;
    }
    Ok(())
}
