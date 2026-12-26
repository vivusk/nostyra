//! Music from a disc that the tests make themselves: 16 sectors of data and two audio tracks,
//! in which every sample is another one.

use std::path::{Path, PathBuf};

use super::*;
use crate::bus::CLOCK;
use crate::disc::Discs;
use crate::memory::MemoryBox;

const PLAY_TRACKS: u32 = 20;
const PLAY_SECTORS: u32 = 21;
const PAUSE: u32 = 22;
const RELEASE: u32 = 23;
const READ: u32 = 16;
const POSITION: u32 = 34;
/// The first sectors of both audio tracks, and the end of the disc.
const SECOND: u32 = 150 + 16;
const THIRD: u32 = SECOND + 6;
const END: u32 = THIRD + 5;
const ANSWER: u32 = 0x8C10_0000;

fn sample(number: u32) -> [i16; 2] {
    [(number * 7 + 1) as i16, (number * 5) as i16 ^ 0x5555]
}

/// Removed when the test is over.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_disc(folder: &Path) -> PathBuf {
    let mut data = vec![0; 16 * 2048];
    data[..15].copy_from_slice(b"SEGA SEGAKATANA");
    let music: Vec<u8> = (0..(END - SECOND) * SECTOR as u32)
        .flat_map(sample)
        .flat_map(i16::to_le_bytes)
        .collect();
    let sheet = "FILE \"data.bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n\
        FILE \"music.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n\
        TRACK 03 AUDIO\n    INDEX 01 00:00:06\n";
    let path = folder.join("disc.cue");
    std::fs::write(folder.join("data.bin"), data).expect("data");
    std::fs::write(folder.join("music.bin"), music).expect("music");
    std::fs::write(&path, sheet).expect("sheet");
    path
}

struct Player {
    bus: Bus,
    memory: MemoryBox,
    time: u64,
    _folder: Folder,
}

impl Player {
    /// A machine whose sound chip plays the left side left and the right side right.
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nostyra-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let mut bus = Bus::new();
        bus.drive.discs = Discs::open(&write_disc(&folder)).expect("disc");
        for (register, value) in [(0x2040, 0xF1F), (0x2044, 0xF0F), (0x2800, 15)] {
            bus.aica.write(register, 4, value, 0);
        }
        Self {
            bus,
            memory: MemoryBox::new(),
            time: 0,
            _folder: Folder(folder),
        }
    }

    fn run_until(&mut self, time: u64) {
        while self.time < time {
            let next = self.bus.due.iter().copied().min().unwrap_or(time);
            self.time = next.clamp(self.time, time);
            self.bus.handle_events(self.memory.parts(), self.time);
        }
        self.bus.aica.finish(time);
    }

    /// Runs so many sectors of music.
    fn run(&mut self, sectors: u32) {
        self.run_until(self.time + u64::from(sectors) * CLOCK / 75);
    }

    fn command(&mut self, command: u32, parameters: [u32; 4]) {
        assert_ne!(self.bus.request_drive(command, parameters), 0);
        self.bus.serve_drive();
        let due = self.bus.due[Event::Drive as usize];
        self.run_until(due);
        self.bus.stop_drive();
    }

    /// What was heard, without the silence around it.
    fn heard(&mut self) -> Vec<[i16; 2]> {
        let heard = std::mem::take(&mut self.bus.aica.chip.heard);
        let heard = heard.as_chunks::<2>().0;
        let is_loud = |sample: &[i16; 2]| *sample != [0; 2];
        let first = heard.iter().position(is_loud).unwrap_or(0);
        let last = heard.iter().rposition(is_loud).map_or(0, |last| last + 1);
        heard[first..last.max(first)].to_vec()
    }

    /// Kind, track, and sector within the track and on the disc.
    fn position(&mut self) -> [u32; 4] {
        self.command(POSITION, [1, 14, ANSWER, 0]);
        let mut answer = [0; 16];
        self.memory.parts().read(ANSWER, &mut answer);
        assert_eq!((answer[0], answer[2], answer[3]), (0, 0, 14));
        let frame = |at: usize| u32::from_be_bytes([0, answer[at], answer[at + 1], answer[at + 2]]);
        [answer[1].into(), answer[5].into(), frame(7), frame(11)]
    }
}

/// Samples of the disc's sectors as the chip gives them back: its loudest level takes a little.
fn sectors(first: u32, end: u32) -> Vec<[i16; 2]> {
    let gain = crate::voice::send_gain(15);
    let quiet = |sample: i16| {
        let once = (i32::from(sample) * gain) >> 16;
        ((i64::from(once) * i64::from(gain)) >> 16) as i16
    };
    let numbers = (first - SECOND) * SECTOR as u32..(end - SECOND) * SECTOR as u32;
    numbers.map(|number| sample(number).map(quiet)).collect()
}

#[test]
fn a_track_is_played_to_its_end_as_often_as_wanted() {
    let mut player = Player::new("track");
    player.command(PLAY_TRACKS, [2, 2, 1, 0]);
    assert_eq!(player.bus.drive_status(), 3);
    player.run(9);
    let [kind, track, within, frame] = player.position();
    assert_eq!((kind, track, frame - within), (status::PLAYS, 2, SECOND));
    player.run(10);
    let once = sectors(SECOND, THIRD);
    assert!(player.heard() == [once.clone(), once].concat());
    assert_eq!(player.position()[0], status::ENDED);
    assert!(!player.bus.aica.chip.music.is_on);
    // Up to the end of the disc.
    player.command(PLAY_TRACKS, [2, 3, 0, 0]);
    player.run(15);
    assert!(player.heard() == sectors(SECOND, END));
    // Without an end.
    player.command(PLAY_SECTORS, [THIRD, THIRD + 1, 15, 0]);
    player.run(100);
    assert_eq!(player.position(), [status::PLAYS, 3, 0, THIRD]);
}

#[test]
fn music_goes_on_where_it_was_paused_and_ends_when_the_head_moves() {
    let mut player = Player::new("pause");
    player.command(PLAY_SECTORS, [SECOND, END, 0, 0]);
    player.run(4);
    player.command(PAUSE, [0; 4]);
    let before = player.heard();
    let [kind, _, _, frame] = player.position();
    assert_eq!(kind, status::PAUSED);
    let whole = sectors(SECOND, END);
    assert!(before[..] == whole[..before.len()]);
    let sectors_before = before.len() / SECTOR;
    assert_eq!(frame, SECOND + sectors_before as u32);
    player.run(3);
    assert!(player.heard().is_empty());
    player.command(RELEASE, [0; 4]);
    player.run(3);
    let after = player.heard();
    assert!(after.len() > SECTOR);
    assert!(after[..] == whole[sectors_before * SECTOR..][..after.len()]);
    player.command(READ, [150, 1, ANSWER, 0]);
    player.heard();
    player.run(3);
    assert!(player.heard().is_empty());
    assert_eq!(player.position()[0], status::NONE);
}

#[test]
fn nobody_hears_when_the_chip_is_looked_at_or_saved() {
    fn sync(bus: &mut Bus, codec: &mut StateCodec<'_>) {
        codec.item(&mut bus.due);
        codec.item(&mut bus.drive);
        codec.item(&mut bus.aica);
    }
    let run = |name: &str, step: u64, is_saved: bool| {
        let mut player = Player::new(name);
        player.command(PLAY_SECTORS, [SECOND, END, 2, 0]);
        let end = player.time + CLOCK / 4;
        let mut heard = Vec::new();
        while player.time < end {
            player.run_until((player.time + step).min(end));
            heard.append(&mut player.bus.aica.chip.heard);
            if is_saved {
                let mut size = StateCodec::measure(0, 1);
                sync(&mut player.bus, &mut size);
                let mut bytes = vec![0; size.position()];
                sync(&mut player.bus, &mut StateCodec::save(&mut bytes, 0, 1));
                let mut other = Player::new(&format!("{name}-other"));
                sync(&mut other.bus, &mut StateCodec::load(&bytes, 0, 1));
                other.bus.after_loading(player.time);
                other.time = player.time;
                player = other;
            }
        }
        heard
    };
    let expected = run("whole", CLOCK, false);
    assert!(expected.iter().any(|sample| *sample != 0));
    assert!(run("steps", CLOCK / 9973, false) == expected);
    assert!(run("saved", CLOCK / 97, true) == expected);
}

#[test]
fn effects_get_the_music_too() {
    let mut player = Player::new("effects");
    let aica = &mut player.bus.aica;
    // Only the first effect is heard, on the left.
    for (register, value) in [(0x2040, 0), (0x2044, 0), (0x2000, 0xF1F)] {
        aica.write(register, 4, value, 0);
    }
    // The right side of the disc by almost 1, then into that effect.
    for (register, value) in [
        (0x3000, 0x7FF8),
        (0x3404, 1 << 15 | 0x31 << 7 | 1 << 13),
        (0x3408, 2),
        (0x3418, 1 << 12 | 2),
    ] {
        aica.write(register, 4, value, 0);
    }
    player.command(PLAY_TRACKS, [3, 3, 0, 0]);
    player.run(12);
    let heard = player.heard();
    let expected = sectors(THIRD, END);
    assert_eq!(heard.len(), expected.len());
    for (heard, expected) in heard.iter().zip(&expected) {
        assert_eq!(heard[1], 0);
        assert!(
            heard[0].abs_diff(expected[1]) <= 24,
            "{heard:?} {expected:?}"
        );
    }
    // Nothing of it stays there.
    player.run(2);
    assert!(player.heard().is_empty());
}
