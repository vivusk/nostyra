//! The console with everything around it: a graphics chip that draws beside it, a memory
//! card, and the discs of a game.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use nostyra_core_kit::state_codec::StateCodec;
use nostyra_core_kit::SavedState;

use crate::card::Card;
use crate::console::Console;
use crate::disc::Disc;
#[cfg(not(target_arch = "wasm32"))]
use crate::drawing::Drawing;
#[cfg(not(target_arch = "wasm32"))]
use crate::gpu::Gpu;
use crate::model::Model;
#[cfg(target_arch = "wasm32")]
use crate::page::{self, Drawing};
use crate::peek::Answers;
use crate::wii::{Grip, Saves};

/// Seconds from 1970 to 2000, where the console's clock begins.
const TO_2000: i64 = 946_684_800;
/// In the game's save folder: the card in slot A, as Dolphin has it.
pub const CARD_FILE: &str = "gamecube-card-a.raw";
/// The pipelines that a game used: next time they are ready. In the same folder, where Dolphin
/// also keeps what can be made again: neither synced nor backed up.
const PIPELINES: &str = "User/Cache/nostyra-gamecube.pipelines";

/// A picture as the frontend wants it.
pub struct Shown {
    pub pixels: Vec<u32>,
    pub size: [usize; 2],
}

/// The newest picture, if nobody took it yet.
type Newest = Arc<Mutex<Option<Shown>>>;
/// The graphics chip's part of a state, and from which moment.
pub type Kept = Arc<Mutex<Option<(u64, Arc<[u8]>)>>>;

pub struct Player {
    pub console: Console,
    drawing: Drawing,
    newest: Newest,
    pub shown: Shown,
    pub sound: Vec<i16>,
    pub discs: Vec<PathBuf>,
    pub disc: usize,
    pub message: Option<String>,
    pipelines: Option<PathBuf>,
    pub scale: u32,
    wide: bool,
    draws: bool,
    /// Goes up with everything that changes the pictures.
    moment: u64,
    kept: Kept,
    /// The Wii's saves.
    pub saves: Saves,
    pub grip: Grip,
}

#[cfg(not(target_arch = "wasm32"))]
fn show(gpu: &Gpu, newest: &Newest) {
    let Some(bytes) = gpu.read_shown() else {
        return;
    };
    let colours = bytes.as_chunks::<4>().0.iter();
    let shown = Shown {
        pixels: colours
            .map(|&[r, g, b, _]| u32::from_be_bytes([0, r, g, b]))
            .collect(),
        size: gpu.shown_size.map(|n| n as usize),
    };
    *newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(shown);
}

fn open(path: &Path) -> Result<Disc, String> {
    Disc::open(path).map_err(|e| e.to_string())
}

fn start(path: &Path, wide: bool) -> Result<Console, String> {
    let clock = nostyra_core_kit::local_time()
        .map(|seconds| (seconds - TO_2000).clamp(0, u32::MAX.into()) as u32);
    let mut console = crate::wii::start(path, clock, wide)?;
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "wasm32",
        all(target_arch = "aarch64", unix)
    ))]
    {
        console.jit = crate::jit::Jit::of(console.hw.model).map(Box::new);
    }
    console.sound.wanted = true;
    Ok(console)
}

impl Player {
    /// `scale` times the console's own resolution; `wide` is a Wii's television of 16:9.
    pub fn open(path: &Path, scale: u32, wide: bool) -> Result<Self, String> {
        let list = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("m3u"));
        let discs = if list {
            disc_image::playlist_entries(path).map_err(|e| e.to_string())?
        } else {
            vec![path.to_owned()]
        };
        let mut console = start(discs.first().ok_or("The list has no disc.")?, wide)?;
        if console.hw.model == Model::GameCube {
            console.exi.cards[0] = Some(Card::formatted(0, console.hw.is_japanese()));
        }
        let newest = Newest::default();
        let (drawing, answers) = Self::drawing(scale, &newest)
            .map_err(|e| format!("The graphics card cannot be used: {e}"))?;
        console.gx.recorder.answers = answers;
        console.gx.recorder.on = true;
        Ok(Self {
            console,
            drawing,
            newest,
            shown: Shown {
                pixels: vec![0; 640 * 480],
                size: [640, 480],
            },
            sound: Vec::new(),
            discs,
            disc: 0,
            message: None,
            pipelines: None,
            scale,
            wide,
            draws: true,
            moment: 0,
            kept: Kept::default(),
            saves: Saves::default(),
            grip: Grip::default(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn drawing(scale: u32, newest: &Newest) -> Result<(Drawing, Answers), String> {
        let gpu = Gpu::new(scale)?;
        let answers = gpu.answers();
        let to = newest.clone();
        let drawing = Drawing::new(gpu, move |gpu| show(gpu, &to)).map_err(|e| e.to_string())?;
        Ok((drawing, answers))
    }

    /// In a page the resolution was chosen when the graphics chip was asked for.
    #[cfg(target_arch = "wasm32")]
    fn drawing(_: u32, _: &Newest) -> Result<(Drawing, Answers), String> {
        let drawing = Drawing::new().ok_or("it is not there")?;
        let answers = drawing.ask(|gpu| gpu.answers()).unwrap_or_default();
        Ok((drawing, answers))
    }

    /// Runs one field of the picture.
    pub fn run_field(&mut self) {
        self.console.run_field();
        self.console.take_sound(&mut self.sound);
        if let Some(wii) = &self.console.wii {
            let problem = self.saves.field_passed(&wii.ios);
            self.message = problem.or(self.message.take());
        }
        self.moment += 1;
        let drawn = self.drawing.draw(self.console.gx.take_scene());
        if self.draws && !drawn {
            self.message = Some("The graphics card stopped working.".into());
        }
        self.draws = drawn;
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shown) = newest.take() {
            self.shown = shown;
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.shown.size = self.drawing.shown_size();
        }
        if let Some((pixels, size)) = self.console.picture_in_memory() {
            #[cfg(target_arch = "wasm32")]
            self.drawing.show_pixels(&pixels, size);
            self.shown = Shown { pixels, size };
        }
    }

    /// The button on the console. Memory that others look at stays where it is.
    pub fn reset(&mut self) {
        let mut console = match start(&self.discs[self.disc], self.wide) {
            Ok(console) => console,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let old = &mut self.console;
        if let (Some(old), Some(new)) = (&old.wii, &mut console.wii) {
            self.message = self.saves.restart(&old.ios, &mut new.ios);
        }
        old.ram.copy_from_slice(&console.ram);
        std::mem::swap(&mut old.ram, &mut console.ram);
        std::mem::swap(&mut old.exi.cards, &mut console.exi.cards);
        for (new, old) in console.hw.pads.iter_mut().zip(&old.hw.pads) {
            *new = *old;
        }
        console.gx.recorder.answers = old.gx.recorder.answers.clone();
        console.gx.recorder.on = true;
        self.console = console;
        self.moment += 1;
        self.drawing.ask(|gpu| gpu.restore(&[]));
    }

    /// The game's folder: for what makes its next start smoother, and because a new card
    /// begins with the saves that Dolphin has there.
    pub fn use_folder(&mut self, folder: &Path) {
        if let Some(card) = &mut self.console.exi.cards[0] {
            if !folder.join(CARD_FILE).exists() {
                let count = card.add_saves_of_dolphin(folder);
                if count != 0 {
                    self.message = Some(format!("Saves copied from Dolphin: {count}"));
                }
            }
        }
        if let Some(wii) = &mut self.console.wii {
            self.message = self.saves.attach(&mut wii.ios, folder);
        }
        let path = folder.join(PIPELINES);
        if let Ok(used) = std::fs::read(&path) {
            self.drawing.ask(move |gpu| gpu.expect(&used));
        }
        self.pipelines = Some(path);
    }

    /// The disc that was in the drive when a state was made.
    fn put_in(&mut self, disc: usize) {
        if disc == self.disc {
            return;
        }
        let Some(path) = self.discs.get(disc) else {
            return;
        };
        match open(path) {
            Ok(new) => (self.console.disc, self.disc) = (Some(new), disc),
            Err(error) => self.message = Some(error),
        }
    }

    /// The graphics chip's part of a state, once a moment. In a page it may have to come
    /// first, see `page::web_state_ready`.
    fn pictures(&mut self) -> Option<Arc<[u8]>> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, pictures)) = kept.as_ref().filter(|(of, _)| *of == self.moment) {
            return Some(pictures.clone());
        }
        drop(kept);
        self.ask_for_pictures(self.console.gx.recorder.copy_places())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ask_for_pictures(&mut self, places: Vec<u32>) -> Option<Arc<[u8]>> {
        let pictures = self.drawing.ask(move |gpu| gpu.pictures(&places));
        let pictures: Arc<[u8]> = pictures.unwrap_or_default().into();
        self.kept = Arc::new(Mutex::new(Some((self.moment, pictures.clone()))));
        Some(pictures)
    }

    #[cfg(target_arch = "wasm32")]
    fn ask_for_pictures(&mut self, places: Vec<u32>) -> Option<Arc<[u8]>> {
        let pictures = self.drawing.ask(|gpu| gpu.order_pictures(&places))?;
        page::want(self.moment, pictures, self.kept.clone());
        None
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(wii) = &self.console.wii {
            // There is nobody left to tell.
            let _ = self.saves.finish(&wii.ios);
        }
        if let Some(path) = &self.pipelines {
            if let Some(used) = self.drawing.ask(|gpu| gpu.used()) {
                // Without it the next start is a little less smooth.
                let folder = path.parent().map(std::fs::create_dir_all);
                let _ = folder.map(|_| std::fs::write(path, used));
            }
        }
    }
}

/// The machine's state, and behind it which disc is in the drive and the pictures that
/// only the graphics chip has.
impl SavedState for Player {
    const VERSION: u32 = Console::VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        self.console.tag()
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        self.console.sync_state(codec, battery_ram);
    }

    fn state_size(&mut self) -> usize {
        self.console.state_size() + 4 + self.pictures().map_or(0, |pictures| pictures.len())
    }

    fn save_state(&mut self, buffer: &mut [u8]) -> bool {
        let own = self.console.state_size();
        let disc = (self.disc as u32).to_le_bytes();
        let Some(pictures) = self.pictures() else {
            return false;
        };
        let end = own + 4 + pictures.len();
        if buffer.len() < end {
            return false;
        }
        buffer[own..own + 4].copy_from_slice(&disc);
        buffer[own + 4..end].copy_from_slice(&pictures);
        // Whatever more room there is ends the list of pictures.
        buffer[end..].fill(0);
        self.console.save_state(&mut buffer[..own])
    }

    fn load_state(&mut self, buffer: &[u8]) -> bool {
        if !self.console.load_state(buffer) {
            return false;
        }
        self.moment += 1;
        self.console.gx.take_scene();
        let rest = &buffer[self.console.state_size()..];
        let (disc, pictures) = rest.split_first_chunk().unwrap_or((&[0; 4], &[]));
        self.put_in(u32::from_le_bytes(*disc) as usize);
        let pictures = pictures.to_vec();
        self.drawing.ask(move |gpu| gpu.restore(&pictures));
        true
    }
}
