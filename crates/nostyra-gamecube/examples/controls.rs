//! Plays a game as the app does, after a script: `controls <file> <fields> <script> [folder for
//! saves]`. The script is text like `100-110 A; 200-400 LX=1 R; 300 P=0.2,-0.5`: fields, then
//! buttons (A B X Y L R L2 R2 L3 R3 START SELECT UP DOWN LEFT RIGHT), sticks (LX LY RX RY from
//! -1 to 1, right and down) and a finger on the picture. `SHOTS=folder` keeps every
//! `EVERY`-th picture, `GRIP=name` chooses the Wii's controls, `SOUND=file` keeps the sound,
//! `WIDE=1` is a television of 16:9.

use std::io::Write;
use std::path::Path;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_gamecube_libretro::player::Player;
use nostyra_gamecube_libretro::wii::Grip;

const BUTTONS: [&str; 16] = [
    "B", "Y", "SELECT", "START", "UP", "DOWN", "LEFT", "RIGHT", "A", "X", "L", "R", "L2", "R2",
    "L3", "R3",
];

fn to_stick(text: &str) -> i16 {
    (text.parse::<f32>().unwrap_or(0.0) * 32767.0) as i16
}

/// What the script holds in a field.
fn input(script: &str, field: u64) -> Input {
    let mut input = Input::NONE;
    input.devices[1..].fill(0);
    for line in script.split([';', '\n']) {
        let mut words = line.split_whitespace();
        let fields = words.next().unwrap_or("");
        let (from, to) = fields.split_once('-').unwrap_or((fields, fields));
        let [Ok(from), Ok(to)] = [from, to].map(str::parse::<u64>) else {
            continue;
        };
        if !(from..=to).contains(&field) {
            continue;
        }
        for word in words {
            if let Some(button) = BUTTONS.iter().position(|name| *name == word) {
                input.pads[0] |= 1 << button;
            }
            let Some((name, value)) = word.split_once('=') else {
                continue;
            };
            if let Some(axis) = ["LX", "LY", "RX", "RY"].iter().position(|it| *it == name) {
                input.sticks[0][axis] = to_stick(value);
            }
            if let ("P", Some((x, y))) = (name, value.split_once(',')) {
                input.pointer = Some([to_stick(x), to_stick(y)]);
            }
        }
    }
    input
}

fn save(path: &str, pixels: &[u32], size: [usize; 2]) -> std::io::Result<()> {
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(file, "P6 {} {} 255", size[0], size[1])?;
    pixels
        .iter()
        .try_for_each(|pixel| file.write_all(&pixel.to_be_bytes()[1..]))
}

fn keep(player: &mut Player, path: &str) -> Result<(), String> {
    let mut state = vec![0; player.state_size()];
    if !player.save_state(&mut state) {
        return Err("no state".into());
    }
    std::fs::write(path, state).map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("which file?")?;
    let fields: u64 = args.next().and_then(|n| n.parse().ok()).unwrap_or(600);
    let script = args.next().unwrap_or_default();
    let folder = args.next();
    let setting = |name: &str| std::env::var(name).ok();
    let every: u64 = setting("EVERY").and_then(|n| n.parse().ok()).unwrap_or(60);
    let mut player = Player::open(Path::new(&file), 1, setting("WIDE").is_some())?;
    player.grip = setting("GRIP").map_or(Grip::default(), |name| Grip::of(&name));
    if let Some(folder) = &folder {
        player.set_save_directory(Path::new(folder));
    }
    // `LOAD=file` goes on from a state, `KEEP=file` leaves one at the end.
    if let Some(path) = setting("LOAD") {
        let state = std::fs::read(path).map_err(|e| e.to_string())?;
        if !player.load_state(&state) {
            return Err("not a state of this game".into());
        }
    }
    // `KEEP_AT=100` leaves one more after that field, in a file with the number behind its name.
    let middle: Option<u64> = setting("KEEP_AT").and_then(|n| n.parse().ok());
    let mut sound: Vec<i16> = Vec::new();
    for field in 1..=fields {
        let outputs = Outputs {
            video: true,
            audio: true,
        };
        player.step(&input(&script, field), outputs);
        if let Some(message) = player.message() {
            println!("{field}: {message}");
        }
        sound.append(player.audio());
        if let (Some(shots), 0) = (setting("SHOTS"), field % every) {
            let shown = &player.shown;
            let path = format!("{shots}/{field:06}.ppm");
            save(&path, &shown.pixels, shown.size).map_err(|e| e.to_string())?;
        }
        if let (Some(path), true) = (setting("KEEP"), middle == Some(field)) {
            keep(&mut player, &format!("{path}.{field}"))?;
        }
    }
    let hw = &player.console.hw;
    let (whole, fifty) = (hw.get(0x206C) & 1 != 0, hw.fifty());
    let wide = player.console.is_wide();
    println!("wide {wide}, whole pictures {whole}, fifty fields {fifty}");
    for note in &player.console.notes {
        println!("note: {note}");
    }
    if let Some(path) = setting("KEEP") {
        keep(&mut player, &path)?;
    }
    if let Some(path) = setting("SOUND") {
        let bytes: Vec<u8> = sound.iter().flat_map(|by| by.to_le_bytes()).collect();
        std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}
