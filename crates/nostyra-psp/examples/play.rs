//! Runs a game and saves pictures of it, and says what it took:
//! `cargo run --release -p nostyra-psp --example play -- <game> <folder> <step>...`
//! with steps such as `600` (pictures), `start:5` (a button for so many pictures), `shot`,
//! `threads:3`, `hash`, `where`, `log` (what the program says), `trace` (all calls of the
//! system), `quiet`, `save:<file>` and `load:<file>` (states), `ram:<file>`, `kinds` (with the
//! feature `profile`), `sound:<file>` (everything heard since the last one, as WAV); `stick:<right>,<down>` leaves the stick there, in percent;
//! `stick-in:<folder>` puts the memory stick there.

use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use nostyra_core_kit::{Machine, SavedState};
use nostyra_psp_libretro::console::{Console, HIGH, WIDE};

const BUTTONS: [(&str, u32); 12] = [
    ("select", 0x1),
    ("start", 0x8),
    ("up", 0x10),
    ("right", 0x20),
    ("down", 0x40),
    ("left", 0x80),
    ("l", 0x100),
    ("r", 0x200),
    ("triangle", 0x1000),
    ("circle", 0x2000),
    ("cross", 0x4000),
    ("square", 0x8000),
];

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// An image that needs no compression: PPM.
fn save_picture(dots: &[u32], path: &Path) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    writeln!(file, "P6 {WIDE} {HIGH} 255")?;
    let bytes = dots
        .iter()
        .flat_map(|dot| [(dot >> 16) as u8, (dot >> 8) as u8, *dot as u8]);
    file.write_all(&bytes.collect::<Vec<u8>>())
}

fn save_sound(samples: &[i16], path: &str) -> std::io::Result<()> {
    let size = 2 * samples.len() as u32;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend(44_100_u32.to_le_bytes());
    bytes.extend((4 * 44_100_u32).to_le_bytes());
    bytes.extend(b"\x04\0\x10\0data");
    bytes.extend(size.to_le_bytes());
    bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    fs::write(path, bytes)
}

fn hash(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, folder, steps @ ..] = &args[..] else {
        return Err("usage: play <game> <folder> <step>...".into());
    };
    let mut console = Console::open(Path::new(game))?;
    console.set_clock(now);
    let mut frame = 0;
    let mut stick = 0x8080;
    let mut heard = Vec::new();
    for step in steps {
        let (what, value) = step.split_once(':').unwrap_or((step, ""));
        match what {
            "shot" => {
                let path = Path::new(folder).join(format!("frame-{frame:06}.ppm"));
                save_picture(&console.picture, &path)?;
                println!("{}", path.display());
            }
            "hash" => {
                let picture = console.picture.iter().flat_map(|dot| dot.to_le_bytes());
                println!(
                    "{frame:6}: memory {:016x} picture {:016x}",
                    hash(console.memory.ram.iter().copied()),
                    hash(picture),
                );
            }
            "sound" => save_sound(&std::mem::take(&mut heard), value)?,
            "ram" => fs::write(value, &console.memory.ram[..])?,
            "save" => {
                let mut state = vec![0; console.state_size()];
                console.save_state(&mut state);
                fs::write(value, state)?;
            }
            "load" => {
                if !console.load_state(&fs::read(value)?) {
                    return Err("the state does not fit".into());
                }
            }
            "stick-in" => console.set_save_directory(Path::new(value)),
            "threads" => console.set_threads(value.parse()?),
            "log" => console.log = Some(|text| println!("  {text}")),
            "trace" => {
                console.log = Some(|text| println!("  {text}"));
                console.traces_calls = true;
            }
            "quiet" => console.traces_calls = false,
            #[cfg(feature = "profile")]
            "kinds" => println!("{}", console.kinds()),
            "where" => println!("{}", console.describe()),
            "stick" => {
                let (right, down) = value.split_once(',').ok_or("stick:<right>,<down>")?;
                let far = |percent: &str| -> Result<u32, Box<dyn Error>> {
                    Ok((128 + percent.parse::<i32>()?.clamp(-100, 100) * 127 / 100) as u32)
                };
                stick = far(right)? | far(down)? << 8;
            }
            _ => {
                let button = BUTTONS.iter().find(|(name, _)| *name == what);
                let count: u32 = if button.is_some() { value } else { what }.parse()?;
                console.kernel.pad = [button.map_or(0, |(_, bit)| *bit), stick];
                let before = console.costs();
                let start = now();
                for _ in 0..count {
                    console.run_picture(true);
                    heard.extend_from_slice(&console.audio);
                }
                frame += count;
                let time = (now() - start) / f64::from(count.max(1));
                println!("{frame:6}: {time:6.2} ms per picture");
                println!("{}", console.costs().since(&before, count));
            }
        }
        if let Some(message) = console.message.take() {
            println!("{frame:6}: {message}");
        }
    }
    Ok(())
}
