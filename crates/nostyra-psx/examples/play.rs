//! Plays a game without a window:
//! `cargo run --release -p nostyra-psx --example play -- <game> <folder> <frames> [script]`.
//!
//! Every 60 frames, and at the end, a picture goes to the folder. The script presses
//! buttons: `100:start,160:,300:cross+up` holds Start from frame 100 to 160, and so on.
//! `every:<n>` changes how often there are pictures. `PLAY_RAM` names a file for the contents of RAM,
//! `PLAY_PROGRAM` a program to start instead of the disc's. With `PLAY_STATES` every frame
//! goes through a save state, which must not change the hash at the end; pictures must not
//! change it either.

use std::path::Path;

use nostyra_core_kit::{Input, Machine, Memory, Outputs, SavedState};
use nostyra_psx_libretro::console::Console;

const NAMES: [&str; 16] = [
    "cross", "square", "select", "start", "up", "down", "left", "right", "circle", "triangle",
    "l1", "r1", "l2", "r2", "l3", "r3",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, folder, frames, rest @ ..] = &args[..] else {
        return Err("usage: play <game> <folder> <frames> [script]".into());
    };
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;
    let frames: u32 = frames.parse()?;
    let mut every = 60;
    let mut script = Vec::new();
    for step in rest.iter().flat_map(|text| text.split(',')) {
        let (at, buttons) = step.split_once(':').ok_or("frame:buttons")?;
        if at == "every" {
            every = buttons.parse()?;
            continue;
        }
        let mut pad = 0;
        for name in buttons.split('+').filter(|name| !name.is_empty()) {
            let bit = NAMES.iter().position(|known| *known == name);
            pad |= 1 << bit.ok_or("unknown button")?;
        }
        script.push((at.parse::<u32>()?, pad));
    }
    let mut console = Console::open(game.as_ref(), &|_| None, false)?;
    if let Some(path) = std::env::var_os("PLAY_PROGRAM") {
        console.start_program(&std::fs::read(path)?);
    }
    console.keep_printed_text();
    let goes_through_states = std::env::var_os("PLAY_STATES").is_some();
    let mut input = Input::NONE;
    for frame in 0..=frames {
        if let Some((_, pad)) = script.iter().find(|(at, _)| *at == frame) {
            input.pads[0] = *pad;
        }
        let video = frame % every == 0 || frame == frames;
        console.step(&input, Outputs { video, audio: true });
        console.audio().clear();
        if goes_through_states {
            let mut state = vec![0; console.state_size()];
            if !console.save_state(&mut state) || !console.load_state(&state) {
                return Err("a state was refused".into());
            }
        }
        print!("{}", console.printed_text());
        if video {
            let picture = console.picture();
            let mut file = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
            for row in picture
                .pixels
                .chunks(picture.stride.max(1))
                .take(picture.height)
            {
                for pixel in &row[..picture.width] {
                    file.extend(&pixel.to_be_bytes()[1..]);
                }
            }
            std::fs::write(folder.join(format!("{frame:06}.ppm")), file)?;
        }
    }
    if let Some(path) = std::env::var_os("PLAY_RAM") {
        std::fs::write(path, console.memory(Memory::Work))?;
    }
    println!("{}", console.describe());
    let mut state = vec![0; console.state_size()];
    console.save_state(&mut state);
    let hash = state.iter().fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    });
    println!("state {hash:016x}");
    Ok(())
}
