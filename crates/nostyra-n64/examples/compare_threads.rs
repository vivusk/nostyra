//! Runs a game twice side by side, with and without the drawing thread, and stops at the first
//! difference in picture, sound or state: `cargo run --release -p nostyra-n64 --example
//! compare_threads -- <rom> <frames> [frames between two states] [state to start from]`.
//! Buttons are pressed by chance, but the same ones in both.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_n64_libretro::console::Console;

const OUTPUTS: Outputs = Outputs {
    video: true,
    audio: true,
};

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    console.save_state(&mut state);
    state
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let rom = std::fs::read(
        args.first()
            .ok_or("usage: compare_threads <rom> <frames>")?,
    )?;
    let (frames, between) = (number(1, 600), number(2, 100).max(1));
    let mut one = Console::new(&rom).ok_or("not a game")?;
    let mut two = Console::new(&rom).ok_or("not a game")?;
    two.draw_on_a_thread(true);
    if !two.draws_on_a_thread() {
        return Err("there is no second thread".into());
    }
    if let Some(path) = args.get(3) {
        let start = std::fs::read(path)?;
        if !one.load_state(&start) || !two.load_state(&start) {
            return Err("not a state of this game".into());
        }
    }
    let mut chance = 0x2545_F491_u32;
    let mut input = Input::NONE;
    for frame in 1..=frames {
        if frame % 8 == 0 {
            chance ^= chance << 13;
            chance ^= chance >> 17;
            chance ^= chance << 5;
            input.pads[0] = (chance & chance >> 9 & 0x3FFF) as _;
            input.sticks[0] = [chance as i16, (chance >> 16) as i16, 0, 0];
        }
        one.run_frame(&input, OUTPUTS);
        two.run_frame(&input, OUTPUTS);
        if *one.audio() != *two.audio() {
            return Err(format!("the sound differs in frame {frame}").into());
        }
        one.audio().clear();
        two.audio().clear();
        let (a, b) = (one.picture(), two.picture());
        if (a.width, a.height, a.pixels) != (b.width, b.height, b.pixels) {
            return Err(format!("the picture differs in frame {frame}").into());
        }
        if (frame % between == 0 || frame == frames) && state(&mut one) != state(&mut two) {
            return Err(format!("the state differs in frame {frame}").into());
        }
    }
    println!("{frames} frames are the same");
    Ok(())
}
