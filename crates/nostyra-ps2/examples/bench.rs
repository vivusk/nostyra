//! Measures the core as an app runs it, with the drawing beside it: milliseconds per field.
//!
//! `bench <file> [state=file] [from=field] [card=file] [press=field:buttons,...]
//! [fields=600] [passes=3] [real] [interpreter]`
//!
//! `from` is the field at which the state was made, for `press`. With `real` fields begin
//! when the console would begin them, otherwise one after the other.

use nostyra_core_kit::Machine;
use nostyra_ps2_libretro::console::Way;
use nostyra_ps2_libretro::player::Player;
use std::path::Path;
use std::time::{Duration, Instant};

const FIELD: Duration = Duration::from_nanos(16_683_333);

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let begins = format!("{name}=");
        arguments.iter().find_map(|a| a.strip_prefix(&begins))
    };
    let number =
        |name: &str, usual: u64| option(name).map_or(usual, |text| text.parse().unwrap_or(usual));
    let read = |name: &str| option(name).map(std::fs::read).transpose();
    let real = arguments.iter().any(|a| a == "real");
    let disc = arguments.first().ok_or("which file?")?;

    let mut player = Player::open(Path::new(disc))?;
    if let Some(card) = read("card").map_err(|e| e.to_string())? {
        if !player.console.side.insert_card(0, Some(card)) {
            return Err("this is no memory card".into());
        }
    }
    player.console.side.held[1].plugged = true;
    if arguments.iter().any(|a| a == "interpreter") {
        player.console.way = Way::Interpreter;
    }
    if let Some(state) = read("state").map_err(|e| e.to_string())? {
        let begun = Instant::now();
        if !player.console.load_state(&state) {
            return Err("the state was refused".into());
        }
        println!("loaded in {:.0} ms", begun.elapsed().as_secs_f64() * 1e3);
    }
    let presses: Vec<(u64, u16)> = option("press")
        .unwrap_or_default()
        .split(',')
        .filter_map(|part| {
            let (field, buttons) = part.split_once(':')?;
            Some((field.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?))
        })
        .collect();
    let mut field = number("from", 0);
    let counts = player.console.counts;
    for pass in 0..number("passes", 3) {
        let mut times = Vec::new();
        let (begun, mut due, mut late) = (Instant::now(), Instant::now(), 0);
        for _ in 0..number("fields", 600).max(1) {
            field += 1;
            let press = presses.iter().rev().find(|(from, _)| *from <= field);
            player.console.side.held[0].buttons = !press.map_or(0, |(_, buttons)| *buttons);
            if real {
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
            let start = Instant::now();
            player.run_field();
            player.audio().clear();
            times.push(start.elapsed().as_secs_f64() * 1e3);
            due += FIELD;
            // Later than the sound that an app keeps in store.
            late += u32::from(Instant::now() > due + 3 * FIELD);
        }
        let whole = begun.elapsed().as_secs_f64() * 1e3 / times.len() as f64;
        if pass == 0 {
            println!("the first fields: {:.0?} ms", &times[..times.len().min(4)]);
        }
        let over = times.iter().filter(|time| **time > 1000.0 / 60.0).count();
        let pairs = times.windows(2).filter(|p| p[0] + p[1] > 2000.0 / 60.0);
        let pairs = pairs.count();
        times.sort_by(f64::total_cmp);
        println!(
            "{whole:.2} ms a field, p99 {:.1}, worst {:.1}, {over} of {} over 16.7, {pairs} pairs over 33.3{}",
            times[times.len() * 99 / 100],
            times[times.len() - 1],
            times.len(),
            if real { format!(", {late} too late for the sound") } else { String::new() },
        );
    }
    let now = player.console.counts;
    let fields = (field - number("from", 0)) as f64;
    println!(
        "the second vector unit: {:.2} ms and {:.0} cycles a field",
        (now.vu1_time - counts.vu1_time) * 1e3 / fields,
        (now.vu1_cycles - counts.vu1_cycles) as f64 / fields,
    );
    Ok(())
}
