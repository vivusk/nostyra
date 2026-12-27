//! Tries saved states with a real program: goes on from one in new machines, with and
//! without translated code, and compares sound and everything else with the machine that
//! just went on.
//!
//! `states <file> at=field [fields=600] [press=field:buttons,...] [card=file] [no-gpu] [two-pads]
//! [broken=how many damaged states to try] [keep=folder] [from=file] [with=folder]`
//!
//! `keep` writes the state, and the end and the sound of what followed; `with` goes on from
//! a state that `keep` wrote, perhaps on another machine, and compares. `from` is a state to
//! begin with instead of field `at`; that is for `keep` alone.

use nostyra_ps2_libretro::console::{Console, Way};
use nostyra_ps2_libretro::gs::gpu::Gpu;
use nostyra_ps2_libretro::state::{sum, HEADER};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Setting {
    path: PathBuf,
    card: Option<Vec<u8>>,
    presses: Vec<(u64, u16)>,
    draws: bool,
    /// The second pad is there, too, as with the players of the app.
    two_pads: bool,
}

impl Setting {
    fn start(&self, way: Way) -> Result<Console, String> {
        let mut console = Console::new();
        console.way = way;
        if self.draws {
            console.gs.chip = Some(Box::new(Gpu::new()?));
        }
        console.open(&self.path)?;
        console.side.insert_card(0, self.card.clone());
        console.side.held[1].plugged = self.two_pads;
        Ok(console)
    }

    /// Runs some fields. Gives what was heard.
    fn run(&self, console: &mut Console, fields: u64) -> Vec<i16> {
        let mut heard = Vec::new();
        for _ in 0..fields {
            let next = console.fields + 1;
            let press = self.presses.iter().rev().find(|(from, _)| *from <= next);
            console.side.held[0].buttons = !press.map_or(0, |(_, buttons)| *buttons);
            console.run_field();
            heard.append(&mut console.take_sound());
        }
        heard
    }
}

fn save(console: &mut Console) -> Result<Vec<u8>, String> {
    let mut state = vec![0; console.state_size()];
    let saved = console.save_state(&mut state);
    saved.then_some(state).ok_or("nothing was saved".into())
}

fn tell(what: &str, one: &[u8], other: &[u8]) {
    let differ = |(a, b): (&u8, &u8)| a != b;
    let count = one.iter().zip(other).filter(|p| differ(*p)).count();
    let first = one.iter().zip(other).skip(HEADER).position(differ);
    match first {
        None if one.len() == other.len() => println!("  {what}: the same"),
        _ => println!(
            "  {what}: DIFFERENT, {count} bytes from {first:?} on, sizes {} and {}",
            one.len(),
            other.len()
        ),
    }
}

/// Damages states in many ways. The machine must refuse them, or go on without crashing.
fn try_broken(setting: &Setting, state: &[u8], count: u64) -> Result<(), String> {
    let mut seed = 1u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut console = setting.start(Way::Translated)?;
    // Memories are large and take any number: most damage goes elsewhere.
    let zeros = |at: &usize| state[at & !63..][..64].iter().any(|byte| *byte != 0);
    let (mut refused, mut slowest) = (0, 0.0f64);
    for i in 0..count {
        let mut broken = state.to_vec();
        for _ in 0..1 << (random() % 7) {
            let at = HEADER + random() as usize % (state.len() - HEADER - 64);
            let at = if zeros(&at) { at } else { HEADER + at % 4096 };
            broken[at] = random() as u8;
        }
        if i % 4 == 0 {
            broken.truncate(HEADER + random() as usize % (state.len() - HEADER));
        }
        let body = broken.len() - HEADER;
        broken[12..16].copy_from_slice(&(body as u32).to_le_bytes());
        let right = sum(&broken[HEADER..]);
        broken[24..32].copy_from_slice(&right.to_le_bytes());
        println!("  damaged state {i}");
        if !console.load_state(&broken) {
            refused += 1;
            continue;
        }
        let begun = Instant::now();
        setting.run(&mut console, 3);
        slowest = slowest.max(begun.elapsed().as_secs_f64());
    }
    println!("  {count} damaged states: {refused} refused, slowest {slowest:.2} s");
    let whole = console.load_state(state);
    println!("  the whole one afterwards: {whole}");
    Ok(())
}

/// Goes on from the state of another machine and compares with how it went on there.
fn try_other(setting: &Setting, folder: &Path, fields: u64) -> Result<(), String> {
    let read = |name: &str| std::fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}"));
    let (state, end, sound) = (read("at.state")?, read("end.state")?, read("sound")?);
    for way in [Way::Translated, Way::Interpreter] {
        let mut console = setting.start(way)?;
        if !console.load_state(&state) {
            return Err("the state was refused".into());
        }
        println!("{way:?} on {}:", std::env::consts::ARCH);
        tell("saved again at once", &state, &save(&mut console)?);
        let begun = Instant::now();
        let heard = bytes(&setting.run(&mut console, fields));
        let took = begun.elapsed().as_secs_f64() * 1000.0 / fields as f64;
        tell("the end", &end, &save(&mut console)?);
        let same = heard == sound;
        println!("  sound the same: {same}, {took:.1} ms per field");
    }
    Ok(())
}

fn bytes(sound: &[i16]) -> Vec<u8> {
    sound.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let begins = format!("{name}=");
        arguments
            .iter()
            .find_map(|a| a.strip_prefix(&begins).map(str::to_string))
    };
    let number =
        |name: &str, usual: u64| option(name).map_or(usual, |text| text.parse().unwrap_or(usual));
    let presses = option("press").unwrap_or_default();
    let card = option("card").map(std::fs::read).transpose();
    let setting = Setting {
        path: arguments.first().ok_or("which file?")?.into(),
        card: card.map_err(|e| e.to_string())?,
        presses: presses
            .split(',')
            .filter_map(|part| {
                let (field, buttons) = part.split_once(':')?;
                Some((field.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?))
            })
            .collect(),
        draws: !arguments.iter().any(|a| a == "no-gpu"),
        two_pads: arguments.iter().any(|a| a == "two-pads"),
    };
    let (at, fields) = (number("at", 600), number("fields", 600));

    if let Some(folder) = option("with") {
        return try_other(&setting, Path::new(&folder), fields);
    }
    let mut first = setting.start(Way::Translated)?;
    if let Some(file) = option("from") {
        let state = std::fs::read(file).map_err(|e| e.to_string())?;
        if !first.load_state(&state) {
            return Err("the state was refused".into());
        }
    } else {
        setting.run(&mut first, at);
    }
    let begun = Instant::now();
    let state = save(&mut first)?;
    let took = begun.elapsed().as_secs_f64() * 1000.0;
    println!("state of {} bytes at field {at}, {took:.0} ms", state.len());
    if let Some(count) = option("broken").and_then(|text| text.parse().ok()) {
        return try_broken(&setting, &state, count);
    }
    if let Some(folder) = option("keep") {
        let sound = bytes(&setting.run(&mut first, fields));
        let end = save(&mut first)?;
        for (name, bytes) in [("at.state", &state), ("end.state", &end), ("sound", &sound)] {
            std::fs::write(Path::new(&folder).join(name), bytes).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    // The same without ever saving, then from the state in both ways, all at once.
    let runs: Vec<_> = std::thread::scope(|scope| {
        let go_on = |way: Way| {
            let (setting, state) = (&setting, &state);
            scope.spawn(move || -> Result<_, String> {
                let mut console = setting.start(way)?;
                let begun = Instant::now();
                if !console.load_state(state) {
                    return Err("the state was refused".into());
                }
                let took = begun.elapsed().as_secs_f64() * 1000.0;
                let again = save(&mut console)?;
                let sound = setting.run(&mut console, fields);
                Ok((
                    format!("{way:?}, loaded in {took:.0} ms"),
                    again,
                    sound,
                    save(&mut console)?,
                ))
            })
        };
        let loaded = [go_on(Way::Translated), go_on(Way::Interpreter)];
        let never = scope.spawn(|| -> Result<_, String> {
            let mut console = setting.start(Way::Translated)?;
            setting.run(&mut console, at);
            let sound = setting.run(&mut console, fields);
            Ok((
                "never saved".into(),
                state.clone(),
                sound,
                save(&mut console)?,
            ))
        });
        let mut runs: Vec<_> = loaded.into_iter().map(|run| run.join()).collect();
        runs.push(never.join());
        runs
    });
    let sound = setting.run(&mut first, fields);
    let end = save(&mut first)?;
    for run in runs {
        let (name, again, own_sound, own_end) = run.map_err(|_| "a run broke off")??;
        println!("{name}:");
        tell("saved again at once", &state, &again);
        tell("the end", &end, &own_end);
        println!(
            "  sound: {}, {} samples",
            if sound == own_sound {
                "the same"
            } else {
                "DIFFERENT"
            },
            sound.len()
        );
    }
    Ok(())
}
