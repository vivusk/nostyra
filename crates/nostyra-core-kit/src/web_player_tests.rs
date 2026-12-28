//! The web player with a toy machine that reads its game piece by piece.
#![allow(clippy::unwrap_used)]

use std::ffi::{c_uint, CStr};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::web_player::{SavedMemory, WebPlayer};
use crate::*;

struct Disc {
    file: content_file_source::ContentFile,
    track: PathBuf,
    last: u8,
    battery: [u8; 4],
    card: [u8; 2],
    /// The card is named after the game, and there are two more.
    cards: Option<[[u8; 3]; 2]>,
    pixels: [u32; 6],
    samples: Vec<i16>,
    stick: Vec<(String, u64, Vec<u8>)>,
    colour: Option<String>,
}

const COLOUR: &CStr = c"disc_colour";

state_fields!(Disc: last);

impl SavedState for Disc {
    const VERSION: u32 = 1;
    const MAX_BATTERY_RAM: usize = 4;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTDISC"
    }

    fn battery_ram_size(&self) -> usize {
        4
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        codec.battery_ram(&mut self.battery, battery_ram);
        codec.item(self);
    }
}

impl Machine for Disc {
    const NAME: &'static CStr = c"disc";
    const CORE_VERSION: &'static CStr = c"1.2";
    const EXTENSIONS: &'static CStr = c"cue";
    const BUTTONS: c_uint = 4;
    const LOADS_BY_PATH: bool = true;
    const HAS_POINTER: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[(COLOUR, c"Colour; red|blue")];
    const OPTIONS_CHANGE: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    /// The sheet names the track, in other letters than the file has.
    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let sheet = Path::new(startup.content.path.unwrap());
        let track = content_file_source::read_to_string(sheet).map_err(|e| e.to_string())?;
        let track = sheet.with_file_name(track);
        Ok(Self {
            file: content_file_source::open(&track).map_err(|_| "No track.".to_owned())?,
            track,
            last: 0,
            battery: [0; 4],
            card: [7; 2],
            cards: (startup.content.path == Some("/game/B.cue")).then_some([[1; 3], [2; 3]]),
            pixels: [0x0011_2233, 0x0044_5566, 9, 0x0077_8899, 0, 9],
            samples: Vec::new(),
            stick: Vec::new(),
            colour: (startup.option)(COLOUR),
        })
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 2,
            height: 2,
            max_width: 3,
            max_height: 2,
            aspect_ratio: 1.0,
            fps: 60.0,
            sample_rate: 120.0,
        }
    }

    fn options_changed(&mut self, option: &dyn Fn(&CStr) -> Option<String>) {
        self.colour = option(COLOUR);
    }

    fn reset(&mut self) {
        self.last = 0;
        self.file = content_file_source::open(&self.track).unwrap();
    }

    fn step(&mut self, input: &Input, _: Outputs) {
        let mut byte = [0];
        self.file.read_exact(&mut byte).unwrap();
        self.last = byte[0];
        let left_x = input.sticks[1][0];
        self.samples.extend([input.pads[0] as i16, left_x]);
        self.samples.extend(input.pointer.into_iter().flatten());
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.pixels,
            width: 2,
            height: 2,
            stride: 3,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.samples
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => &mut self.battery,
            _ => &mut [],
        }
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        Some(("card", &mut self.card))
    }

    fn save_file_name(&self) -> Option<String> {
        self.cards.map(|_| "B.1".to_owned())
    }

    fn more_save_files(&mut self) -> Vec<(String, &mut [u8])> {
        let cards = self.cards.iter_mut().flatten().zip(["B.2", "B.3"]);
        cards
            .map(|(card, name)| (name.to_owned(), &mut card[..]))
            .collect()
    }

    fn kept_files_version(&self) -> u32 {
        self.stick.len() as u32
    }

    fn kept_files(&self) -> Vec<KeptFile<'_>> {
        let files = self.stick.iter();
        files
            .map(|(path, time, bytes)| KeptFile {
                path,
                time: *time,
                bytes,
            })
            .collect()
    }

    fn set_kept_files(&mut self, files: &[KeptFile<'_>]) -> Result<(), String> {
        if files.iter().any(|file| file.path == "BAD") {
            return Err("Bad file.".to_owned());
        }
        let files = files.iter();
        self.stick = files
            .map(|file| (file.path.to_owned(), file.time, file.bytes.to_vec()))
            .collect();
        Ok(())
    }

    fn message(&mut self) -> Option<String> {
        let twelve = (self.last == 12).then(|| "twelve".to_owned());
        twelve.or_else(|| self.colour.take())
    }
}

const SHEET: &[u8] = b"TRACK.BIN";
const TRACK: &[u8] = &[10, 11, 12];

fn read(number: u32, offset: u64, to: &mut [u8]) -> bool {
    let from = offset as usize;
    to.copy_from_slice(&[SHEET, TRACK][number as usize][from..from + to.len()]);
    true
}

fn write(player: &mut WebPlayer<Disc>, bytes: &[u8]) {
    player.buffer(bytes.len()).copy_from_slice(bytes);
}

fn started() -> WebPlayer<Disc> {
    started_with("/game/A.cue")
}

fn started_with(sheet: &str) -> WebPlayer<Disc> {
    let mut player = WebPlayer::new(read);
    for (number, (path, file)) in [(sheet, SHEET), ("/game/Track.bin", TRACK)]
        .into_iter()
        .enumerate()
    {
        write(&mut player, path.as_bytes());
        player.add_file(number as u32, file.len() as u64);
    }
    write(&mut player, sheet.as_bytes());
    assert!(player.start(sheet.len()));
    player
}

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

fn message(player: &mut WebPlayer<Disc>) -> String {
    let len = player.take_message();
    String::from_utf8(player.answered()[..len].to_vec()).unwrap()
}

#[test]
fn a_game_runs_from_the_files_of_the_page() {
    let mut player = started();
    player.set_pad(0, 5, [0; 4]);
    player.set_pad(1, 0, [-9, 0, 0, 0]);
    player.set_pad(99, 1, [0; 4]);
    player.run(ALL);
    assert_eq!(player.samples(), [5, -9]);
    let (pixels, width, height) = player.picture();
    assert_eq!((width, height), (2, 2));
    // R, G, B, A in memory.
    assert_eq!(pixels, [0xFF33_2211, 0xFF66_5544, 0xFF99_8877, 0xFF00_0000]);
    player.run(Outputs {
        video: false,
        audio: false,
    });
    assert!(player.samples().is_empty());
    assert_eq!(message(&mut player), "");
    player.run(ALL);
    assert_eq!(player.samples(), [5, -9], "nothing is left over");
    assert_eq!(message(&mut player), "twelve");
    let len = player.describe_core();
    assert_eq!(&player.answered()[..len], b"disc 1.2");
}

#[test]
fn a_reset_can_read_the_files_again() {
    let mut player = started();
    for _ in 0..2 {
        TRACK.iter().for_each(|_| player.run(ALL));
        player.reset();
    }
}

#[test]
fn the_pen_is_seen_as_long_as_it_presses() {
    let mut player = started();
    player.set_pointer(Some([-3, 4]));
    player.run(ALL);
    assert_eq!(player.samples(), [0, 0, -3, 4]);
    player.set_pointer(None);
    player.run(ALL);
    assert_eq!(player.samples(), [0, 0]);
}

#[test]
fn an_option_counts_from_the_start_and_while_the_game_runs() {
    let mut player = started();
    assert_eq!(message(&mut player), "");
    for colour in ["blue", "red"] {
        write(&mut player, format!("disc_colour{colour}").as_bytes());
        player.set_option("disc_colour".len());
        player.run(ALL);
        assert_eq!(message(&mut player), colour);
    }
    write(&mut player, b"/game/A.cue");
    assert!(player.start(11));
    assert_eq!(message(&mut player), "red");
}

#[test]
fn a_game_that_cannot_start_says_why() {
    let mut player = WebPlayer::<Disc>::new(read);
    write(&mut player, b"/game/A.cue");
    player.add_file(0, SHEET.len() as u64);
    write(&mut player, b"/game/A.cue");
    assert!(!player.start(11));
    assert_eq!(message(&mut player), "No track.");
    assert_eq!(message(&mut player), "");
    player.run(ALL);
    assert!(player.samples().is_empty());
    assert_eq!(player.save_state(), 0);
    assert!(!player.load_state());
    assert_eq!(player.read_memory(SavedMemory::Battery), 0);
}

#[test]
fn memory_and_states_go_through_the_buffer() {
    let mut player = started();
    // Shorter and longer files fill what they can, as on the desktop.
    write(&mut player, &[1, 2]);
    assert!(player.write_memory(SavedMemory::Battery));
    assert_eq!(player.read_memory(SavedMemory::Battery), 4);
    assert_eq!(player.answered(), [1, 2, 0, 0]);
    write(&mut player, &[1, 2, 3, 4, 5]);
    assert!(player.write_memory(SavedMemory::Battery));
    // Not the second save file.
    write(&mut player, &[1]);
    assert!(!player.write_memory(SavedMemory::SaveFile));
    write(&mut player, &[1, 2]);
    assert!(player.write_memory(SavedMemory::SaveFile));
    write(&mut player, &[1]);
    assert!(!player.write_memory(SavedMemory::Clock));
    assert_eq!(player.read_memory(SavedMemory::Clock), 0);
    assert_eq!(SavedMemory::of_number(2), Some(SavedMemory::SaveFile));
    assert_eq!(SavedMemory::of_number(3), None);

    player.run(ALL);
    let size = player.save_state();
    let state = player.answered().to_vec();
    assert_eq!(size, state.len());
    write(&mut player, &[0; 4]);
    player.write_memory(SavedMemory::Battery);
    write(&mut player, &state);
    assert!(player.load_state());
    player.read_memory(SavedMemory::Battery);
    assert_eq!(player.answered(), [1, 2, 3, 4]);
    write(&mut player, b"not a state");
    assert!(!player.load_state());
}

#[test]
fn files_named_after_the_game_go_through_the_buffer() {
    let names = |player: &mut WebPlayer<Disc>| {
        let mut names = Vec::new();
        while player.named_file_name(names.len()) > 0 {
            names.push(String::from_utf8(player.answered().to_vec()).unwrap());
        }
        names
    };
    // A second save file with a fixed name is `SavedMemory::SaveFile` alone.
    let mut player = started();
    assert!(names(&mut player).is_empty());
    assert_eq!(player.read_named_file(0), 0);
    write(&mut player, &[]);
    assert!(!player.write_named_file(0));

    let mut player = started_with("/game/B.cue");
    assert_eq!(names(&mut player), ["B.1", "B.2", "B.3"]);
    assert_eq!(player.read_memory(SavedMemory::SaveFile), 0);
    for (index, memory) in [&[7, 7][..], &[1; 3], &[2; 3]].into_iter().enumerate() {
        assert_eq!(player.read_named_file(index), memory.len());
        assert_eq!(player.answered(), memory);
    }
    write(&mut player, &[4, 5, 6]);
    assert!(player.write_named_file(2));
    assert!(!player.write_named_file(0), "another size");
    assert!(!player.write_named_file(3));
    player.read_named_file(2);
    assert_eq!(player.answered(), [4, 5, 6]);
    player.read_named_file(0);
    assert_eq!(player.answered(), [7, 7]);
}

#[test]
fn files_of_programs_go_through_the_buffer_all_at_once() {
    let mut player = started();
    assert_eq!((player.files_version(), player.read_files()), (0, 0));
    let files = [
        KeptFile {
            path: "A/\u{e9}.BIN",
            time: 1 << 33,
            bytes: &[1, 2, 3],
        },
        KeptFile {
            path: "EMPTY",
            time: 0,
            bytes: &[],
        },
    ];
    let mut packed = Vec::new();
    KeptFile::pack(&files, &mut packed);
    write(&mut player, &packed);
    assert!(player.write_files());
    assert_eq!(player.files_version(), 2);
    assert_eq!(player.read_files(), packed.len());
    assert_eq!(player.answered(), packed);
    assert_eq!(KeptFile::unpack(&packed).as_deref(), Some(&files[..]));

    // It is refused if it is cut off, unless a file ends there.
    let second = packed.len() - 21;
    for length in 1..packed.len() {
        let files = KeptFile::unpack(&packed[..length]);
        assert_eq!(files.is_some(), length == second, "{length}");
    }
    write(&mut player, &[0xFF; 40]);
    assert!(!player.write_files());
    assert_eq!(message(&mut player), "");
    let bad = KeptFile {
        path: "BAD",
        ..files[0]
    };
    KeptFile::pack(&[bad], &mut packed);
    write(&mut player, &packed);
    assert!(!player.write_files());
    assert_eq!(message(&mut player), "Bad file.");
    assert_eq!(player.files_version(), 2);

    let mut nothing = WebPlayer::<Disc>::new(read);
    assert_eq!((nothing.files_version(), nothing.read_files()), (0, 0));
    assert!(!nothing.write_files());
}
