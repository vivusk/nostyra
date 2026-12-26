//! Music from a disc that the tests make themselves.

use super::*;
use crate::bus::CLOCK;
use crate::disc::Discs;
use crate::disc_kit::{sample, write_disc, Folder, END, PAUSE as GAP, SECOND, THIRD};
use crate::memory::MemoryBox;

const PLAY_TRACKS: u32 = 20;
const PLAY_SECTORS: u32 = 21;
const PAUSE: u32 = 22;
const RELEASE: u32 = 23;
const READ: u32 = 16;
const POSITION: u32 = 34;
const ANSWER: u32 = 0x8C10_0000;

struct Player {
    bus: Bus,
    memory: MemoryBox,
    time: u64,
    _folder: Folder,
}

impl Player {
    /// A machine whose sound chip plays the left side left and the right side right.
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let mut bus = Bus::new();
        bus.drive.discs = Discs::open(&write_disc(&folder.0, 1)).expect("disc");
        for (register, value) in [(0x2040, 0xF1F), (0x2044, 0xF0F), (0x2800, 15)] {
            bus.aica.write(register, 4, value, 0);
        }
        Self {
            bus,
            memory: MemoryBox::new(),
            time: 0,
            _folder: folder,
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
    player.run(6);
    let [kind, track, within, frame] = player.position();
    assert_eq!((kind, track, frame - within), (status::PLAYS, 2, SECOND));
    player.run(10);
    // The gap before the next track does not belong to it.
    let once = sectors(SECOND, GAP);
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

/// The chip has the first sector of the next turn by then, but nobody has heard it.
#[test]
fn a_pause_in_the_last_sector_costs_no_repeat() {
    for sectors_before in 1..=12 {
        let mut player = Player::new("last");
        player.command(PLAY_SECTORS, [THIRD, END, 2, 0]);
        player.run(sectors_before);
        player.command(PAUSE, [0; 4]);
        player.command(RELEASE, [0; 4]);
        player.run(20);
        let once = END - THIRD;
        // The sector that was heard comes again.
        let heard = player.heard().len() / SECTOR;
        let expected = (3 * once) as usize;
        assert!(
            (expected..=expected + 1).contains(&heard),
            "{sectors_before}: {heard}"
        );
        assert_eq!(player.position()[0], status::ENDED);
    }
}

#[test]
fn data_is_silent() {
    let mut player = Player::new("data");
    player.command(PLAY_SECTORS, [SECOND - 3, SECOND + 1, 0, 0]);
    player.run(8);
    assert!(player.heard() == sectors(SECOND, SECOND + 1));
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
