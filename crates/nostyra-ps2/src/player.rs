//! The console with everything around it: a graphics card that draws beside it, and a
//! memory card.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use crate::console::{Console, Way};
use crate::drawing::{Drawing, Newest, Shown};
use crate::gs::gpu::Gpu;

/// In the game's save folder: the card in the first slot, as other programs have it, with
/// the bytes for checks behind every page.
pub const CARD_FILE: &str = "ps2-card-1.ps2";

pub struct Player {
    pub console: Console,
    newest: Newest,
    pub shown: Shown,
    pub sound: Vec<i16>,
    path: PathBuf,
    pub message: Option<String>,
}

fn start(path: &Path) -> Result<Console, String> {
    let mut console = Console::new();
    let time = nostyra_core_kit::utc_time().zip(nostyra_core_kit::local_time());
    if let Some((greenwich, here)) = time {
        console.set_clock(greenwich, here);
    }
    console.way = Way::Translated;
    console.open(path)?;
    Ok(console)
}

impl Player {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut console = start(path)?;
        console.side.insert_card(0, None);
        let newest = Newest::default();
        let drawing = Gpu::new()
            .and_then(|gpu| Drawing::new(gpu, newest.clone()).map_err(|e| e.to_string()))
            .map_err(|e| format!("The graphics card cannot be used: {e}"))?;
        console.gs.chip = Some(Box::new(drawing));
        Ok(Self {
            console,
            newest,
            shown: Shown {
                pixels: vec![0; 640 * 448],
                size: [640, 448],
                shape: 4.0 / 3.0,
            },
            sound: Vec::new(),
            path: path.to_owned(),
            message: None,
        })
    }

    /// Runs one field of the picture.
    pub fn run_field(&mut self) {
        self.console.run_field();
        self.sound.append(&mut self.console.take_sound());
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shown) = newest.take() {
            self.shown = shown;
        }
    }

    /// Off and on again. Memory that others look at stays where it is, and so do the cards.
    pub fn reset(&mut self) {
        let mut console = match start(&self.path) {
            Ok(console) => console,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let old = &mut self.console;
        old.memory.copy_from_slice(&console.memory);
        std::mem::swap(&mut old.memory, &mut console.memory);
        console.side.take_over(&mut old.side);
        console.gs.chip = old.gs.chip.take();
        self.console = console;
    }
}
