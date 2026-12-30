//! Plays a disc by orders from a file that grows while it runs, to get far into a game
//! without starting again for every step.
//!
//! `live <disc> <orders> [card=file]`. An order is a line of its own:
//! `BUTTONS FIELDS` holds buttons (a hexadecimal number, 0 for none) for so many fields,
//! `see FILE.png` keeps the picture, `card FILE` the memory card, `state FILE` a save state, `sound FILE.wav` what was
//! heard since the last time, `end` ends. After each one it says which field it is.

#[allow(dead_code)]
mod common;

use nostyra_ps2_libretro::player::Player;
use std::path::Path;
use std::time::Duration;

fn obey(player: &mut Player, order: &str) -> Result<(), String> {
    let (first, rest) = order.split_once(' ').ok_or("what?")?;
    let result = match first {
        "see" => {
            // The drawing is a few fields behind.
            std::thread::sleep(Duration::from_millis(100));
            player.run_field();
            let shown = &player.shown;
            let bytes: Vec<u8> = shown
                .pixels
                .iter()
                .flat_map(|pixel| {
                    let [_, r, g, b] = pixel.to_be_bytes();
                    [r, g, b, 255]
                })
                .collect();
            common::save_png(Path::new(rest), shown.size.map(|n| n as u32), &bytes)
        }
        "card" => std::fs::write(rest, player.console.side.card(0).unwrap_or_default()),
        "state" => {
            let mut state = vec![0; player.console.state_size()];
            if !player.console.save_state(&mut state) {
                return Err("there is no state now".into());
            }
            std::fs::write(rest, state)
        }
        "sound" => std::fs::write(rest, common::wave(&std::mem::take(&mut player.sound))),
        _ => {
            let buttons = u16::from_str_radix(first, 16).map_err(|e| e.to_string())?;
            let fields: u32 = rest.parse().map_err(|_| "how many fields?")?;
            player.console.side.held[0].buttons = !buttons;
            for _ in 0..fields {
                player.run_field();
            }
            Ok(())
        }
    };
    result.map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [disc, orders, ..] = &arguments[..] else {
        return Err("which disc, and where do the orders come from?".into());
    };
    let mut player = Player::open(Path::new(disc))?;
    let card = arguments.iter().find_map(|a| a.strip_prefix("card="));
    if let Some(card) = card {
        let data = std::fs::read(card).map_err(|e| e.to_string())?;
        if !player.console.side.insert_card(0, Some(data)) {
            return Err("this is no memory card".into());
        }
    }
    let mut done = 0;
    loop {
        let text = std::fs::read_to_string(orders).unwrap_or_default();
        // The last line may still be on its way.
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let waiting: Vec<&str> = whole.lines().skip(done).collect();
        for order in &waiting {
            if *order == "end" {
                return Ok(());
            }
            if let Err(error) = obey(&mut player, order) {
                println!("{order}: {error}");
            }
            println!("{}: {order}", player.console.fields);
        }
        done += waiting.len();
        if waiting.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
