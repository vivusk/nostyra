//! Runs a game and saves pictures of it, and says what it took:
//! `cargo run --release -p nostyra-dreamcast --example play -- <game> <folder> <step>...`
//! with steps such as `600` (frames), `start:5` (a button for so many frames), `shot`,
//! `save:<file>`, `load:<file>`, `ram:<file>`, `threads:3`, `hash`, `messages`, `where`;
//! `stick:<right>,<down>` leaves the stick there, in percent;
//! `card:<file>` writes the memory card, `putcard:<file>` reads it;
//! `nowait` runs all rounds of loops that only wait; `interpret` translates nothing, `work`
//! says how much was translated;
//! `sound:<file>` writes what was heard since the last one as a WAV file.

#[path = "../tests/random/mod.rs"]
#[allow(dead_code)]
mod random;

use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use nostyra_core_kit::{DiscDrive, Input, Machine, Memory, Outputs, SavedState};
use nostyra_dreamcast_libretro::console::Console;

const BUTTONS: [&str; 14] = [
    "a", "x", "-", "start", "up", "down", "left", "right", "b", "y", "-", "-", "lt", "rt",
];

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// An image that needs no compression: PPM.
fn save_picture(console: &Console, path: &Path) -> std::io::Result<()> {
    let picture = &console.picture;
    let mut file = fs::File::create(path)?;
    writeln!(file, "P6 {} {} 255", picture.width, picture.height)?;
    let bytes: Vec<u8> = picture
        .dots
        .iter()
        .flat_map(|dot| [(dot >> 16) as u8, (dot >> 8) as u8, *dot as u8])
        .collect();
    file.write_all(&bytes)
}

fn save_sound(samples: &[i16], path: &str) -> std::io::Result<()> {
    let size = 2 * samples.len() as u32;
    let mut file = Vec::from(*b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    // 16 bytes of format: PCM with two channels, 44,100 Hz, 16 bits.
    for number in [16, 2 << 16 | 1, 44_100, 176_400, 16 << 16 | 4] {
        file.extend(u32::to_le_bytes(number));
    }
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    fs::write(path, file)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, folder, steps @ ..] = &args[..] else {
        return Err("usage: play <game> <folder> <step>...".into());
    };
    let mut console = Console::open(Path::new(game))?;
    console.bus.profile.clock = Some(now);
    let mut frame = 0;
    let mut stick = [0; 4];
    let mut sound = Vec::new();
    for step in steps {
        let (what, value) = step.split_once(':').unwrap_or((step, ""));
        match what {
            "shot" => {
                let path = Path::new(folder).join(format!("frame-{frame:06}.ppm"));
                save_picture(&console, &path)?;
                println!("{}", path.display());
            }
            "save" => {
                let mut state = vec![0; console.state_size()];
                console.save_state(&mut state);
                fs::write(value, state)?;
            }
            "load" => {
                if !console.load_state(&fs::read(value)?) {
                    return Err("not a state of this game".into());
                }
            }
            "ram" => fs::write(value, console.memory(Memory::Work))?,
            "hash" => {
                let mut state = vec![0; console.state_size()];
                console.save_state(&mut state);
                println!(
                    "{frame:6}: state {:016x} picture {:016x}",
                    random::hash(&state),
                    {
                        let dots = console.picture.dots.iter();
                        random::hash(&dots.flat_map(|dot| dot.to_le_bytes()).collect::<Vec<_>>())
                    }
                );
            }
            "threads" => console.set_threads(value.parse()?),
            "sound" => save_sound(&std::mem::take(&mut sound), value)?,
            "card" => fs::write(value, &console.bus.maple.cards[0].data[..])?,
            "putcard" => console.bus.maple.cards[0]
                .data
                .copy_from_slice(&fs::read(value)?),
            "interpret" => console.jit.is_off = true,
            #[cfg(not(target_os = "ios"))]
            "work" => println!("{:?}", console.jit.work()),
            "nowait" => console.bus.watch.is_off = true,
            "messages" => console.bus.messages.is_on = true,
            "stick" => {
                let (right, down) = value.split_once(',').ok_or("stick:<right>,<down>")?;
                for (to, percent) in stick.iter_mut().zip([right, down]) {
                    *to = percent.parse::<i16>()?.clamp(-100, 100) * 327;
                }
            }
            "open" => console.set_open(true),
            "close" => console.set_open(false),
            "disc" => assert!(console.select(value.parse()?), "The drive is closed."),
            "where" => println!("{}", console.describe()),
            _ => {
                let mut input = Input::NONE;
                input.sticks[0] = stick;
                let frames: u32 = if let Some(button) = BUTTONS.iter().position(|b| *b == what) {
                    input.pads[0] = 1 << button;
                    value.parse()?
                } else {
                    what.parse()?
                };
                let start = now();
                for _ in 0..frames {
                    console.step(
                        &input,
                        Outputs {
                            video: true,
                            audio: true,
                        },
                    );
                    sound.extend_from_slice(&console.audio);
                }
                frame += frames;
                let time = (now() - start) / f64::from(frames.max(1));
                println!("{frame:6}: {time:6.2} ms per frame");
                print!("{}", console.take_costs(frames));
            }
        }
    }
    Ok(())
}
