//! The console with everything around it: a graphics card that draws beside it, and a
//! memory card.

use std::path::{Path, PathBuf};

use crate::console::{Console, Way};
#[cfg(not(target_arch = "wasm32"))]
use crate::drawing::{Drawing, Newest};
#[cfg(not(target_arch = "wasm32"))]
use crate::gs::gpu::Gpu;
use crate::gs::Chip;
#[cfg(target_arch = "wasm32")]
use crate::page::{self, Drawing};

/// A picture as the frontend wants it.
pub struct Shown {
    pub pixels: Vec<u32>,
    pub size: [usize; 2],
    /// Width by height on the television.
    pub shape: f32,
}

/// In the game's save folder: the card in the first slot, as other programs have it, with
/// the bytes for checks behind every page.
pub const CARD_FILE: &str = "ps2-card-1.ps2";

pub struct Player {
    pub console: Console,
    #[cfg(not(target_arch = "wasm32"))]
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
        #[cfg(not(target_arch = "wasm32"))]
        let newest = Newest::default();
        #[cfg(not(target_arch = "wasm32"))]
        let drawing =
            Gpu::new().and_then(|gpu| Drawing::new(gpu, newest.clone()).map_err(|e| e.to_string()));
        #[cfg(target_arch = "wasm32")]
        let drawing = Drawing::new().ok_or("it is not there");
        let drawing = drawing.map_err(|e| format!("The graphics card cannot be used: {e}"))?;
        console.gs.chip = Some(Box::new(drawing) as Box<dyn Chip + Send>);
        Ok(Self {
            console,
            #[cfg(not(target_arch = "wasm32"))]
            newest,
            shown: Shown {
                // In a page pictures never come here.
                #[cfg(target_arch = "wasm32")]
                pixels: Vec::new(),
                #[cfg(not(target_arch = "wasm32"))]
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
        let (begun, fields) = (crate::time::now(), self.console.fields);
        self.console.run_field();
        let rate = if self.console.timing.fifty {
            50.0
        } else {
            60.0
        };
        let time = (crate::time::now() - begun) * rate;
        let low = &mut self.console.gs.low;
        low.took(time, (self.console.fields - fields) as f64);
        self.sound.append(&mut self.console.take_sound());
        self.take_picture();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_picture(&mut self) {
        let newest = self.newest.lock();
        let mut newest = newest.unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(shown) = newest.take() {
            self.shown = shown;
        }
    }

    /// The picture is on the canvas already.
    #[cfg(target_arch = "wasm32")]
    fn take_picture(&mut self) {
        if let Some((size, shape)) = page::shown().filter(|(size, _)| size[0] * size[1] != 0) {
            (self.shown.size, self.shown.shape) = (size, shape);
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
        console.gs.low.choose(old.gs.low.is_chosen());
        self.console = console;
        self.console.gs.restore_picture_memory();
    }
}
