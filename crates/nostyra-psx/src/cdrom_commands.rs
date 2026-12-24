//! The commands of the CD drive, and what happens while the disc turns.

use disc_image::cd_image::to_msf;
use disc_image::playstation_disc_id::DiscRegion;

use crate::cdrom::{activity, kind, mode, stat, Answer, Cdrom};
use crate::console::Console;
use crate::dma::NEVER;

mod error {
    pub const SEEK: u8 = 4;
    pub const PARAMETER: u8 = 0x10;
    pub const COUNT: u8 = 0x20;
    pub const COMMAND: u8 = 0x40;
    pub const NOT_NOW: u8 = 0x80;
}

/// Second answers that no command number stands for.
const SPIN_UP_TIME: u64 = 33_868_800;
const INIT_TIME: u64 = 900_000;
const ID_TIME: u64 = 0x4A00;
const INIT_DELAY: u64 = 0x13CCE - 0xC4E1;

/// Stands for the command that looked for it.
const NO_SUCH_SESSION: u8 = 0xFF;

/// Sectors that the head passes sooner than it jumps over them.
const SHORT_WAY: u32 = 24;

fn from_bcd(value: u8) -> Option<u32> {
    (value & 15 < 10 && value < 0xA0).then(|| u32::from(value >> 4) * 10 + u32::from(value & 15))
}

fn to_bcd(value: u8) -> u8 {
    value / 10 * 16 + value % 10
}

/// How many parameters a command takes, at least and at most.
fn parameter_count(command: u8) -> (u8, u8) {
    match command {
        0x02 => (3, 3),
        0x03 => (0, 1),
        0x0D => (2, 2),
        0x0E | 0x12 | 0x14 => (1, 1),
        0x19 => (1, 16),
        0x1C => (0, 16),
        _ => (0, 0),
    }
}

/// Commands that need a disc.
fn needs_disc(command: u8) -> bool {
    matches!(command, 0x02..=0x09 | 0x0B..=0x0D | 0x10..=0x16 | 0x1A | 0x1B)
}

impl Cdrom {
    fn acknowledge(&self) -> Answer {
        Answer::new(kind::ACKNOWLEDGE, &[self.status()])
    }

    fn refuse(&self, reason: u8) -> Answer {
        Answer::new(kind::ERROR, &[self.status() | stat::ERROR, reason])
    }

    fn finish_later(&mut self, due: u64) {
        self.second = self.command;
        self.second_due = due;
    }

    /// Moves the head to `position`; `next` starts when it is there.
    fn seek(&mut self, position: u32, next: u8, now: u64) {
        let way = position.abs_diff(self.passed);
        let mut time = if position >= self.passed && way <= SHORT_WAY {
            u64::from(way) * self.sector_time()
        } else {
            1_016_064 + u64::from(way) * 37
        };
        if !self.has_motor_on {
            self.has_motor_on = true;
            time += SPIN_UP_TIME;
        }
        self.rest();
        self.second = 0;
        self.second_due = NEVER;
        // What was announced but not yet delivered belongs to the old place.
        if self.announces_sector {
            self.notice = Answer::default();
            self.announces_sector = false;
        }
        self.activity = activity::SEEKING;
        self.next_activity = next;
        self.position = position;
        self.due = now + time.max(1);
    }

    /// Where reading or playing starts.
    fn start_position(&mut self) -> u32 {
        if std::mem::take(&mut self.has_target) {
            self.target
        } else {
            self.position
        }
    }
}

impl Console {
    /// The first answer to the command that the program has sent.
    pub(crate) fn run_command(&mut self, now: u64) -> Option<Answer> {
        let drive = &mut self.cdrom;
        let command = drive.command;
        let given = drive.parameter_count;
        let parameters = drive.parameters;
        if !matches!(command, 0x01..=0x16 | 0x19..=0x1C | 0x1E) {
            return Some(drive.refuse(error::COMMAND));
        }
        let (least, most) = parameter_count(command);
        if !(least..=most).contains(&given) {
            return Some(drive.refuse(error::COUNT));
        }
        let Some(disc) = self.discs.current().filter(|_| !drive.is_open) else {
            // It finds out first that there is none.
            return Some(if command == 0x1A && !drive.is_open {
                drive.finish_later(now + ID_TIME);
                drive.acknowledge()
            } else if needs_disc(command) {
                drive.refuse(error::NOT_NOW)
            } else {
                self.run_command_without_disc(now)?
            });
        };
        if needs_disc(command) && command != 0x02 && now < drive.known_at {
            return Some(drive.refuse(error::NOT_NOW));
        }
        let tracks = disc.image.tracks();
        let acknowledge = drive.acknowledge();
        match command {
            0x02 => {
                let [minute, second, frame] =
                    [parameters[0], parameters[1], parameters[2]].map(from_bcd);
                match (minute, second, frame) {
                    (Some(minute), Some(second @ 0..60), Some(frame @ 0..75)) => {
                        drive.target = (minute * 60 + second) * 75 + frame;
                        drive.has_target = true;
                    }
                    _ => return Some(drive.refuse(error::PARAMETER)),
                }
            }
            0x03 => {
                let track = if given == 1 { parameters[0] } else { 0 };
                let position = match from_bcd(track) {
                    None => return Some(drive.refuse(error::PARAMETER)),
                    Some(0) => drive.start_position(),
                    Some(number) => {
                        drive.has_target = false;
                        let wanted = tracks.iter().find(|t| u32::from(t.number) == number);
                        wanted
                            .unwrap_or_else(|| disc.image.track_at(drive.passed))
                            .start
                    }
                };
                drive.skip = 0;
                if drive.activity != activity::PLAYING || position != drive.position {
                    drive.seek(position, activity::PLAYING, now);
                }
            }
            0x04 | 0x05 => {
                if drive.activity != activity::PLAYING {
                    return Some(drive.refuse(error::NOT_NOW));
                }
                drive.skip = if command == 4 { 10 } else { -10 };
            }
            0x06 | 0x1B => {
                let is_reading =
                    drive.activity == activity::READING || drive.next_activity == activity::READING;
                if drive.has_target || !is_reading {
                    let position = drive.start_position();
                    drive.seek(position, activity::READING, now);
                }
            }
            0x07 => {
                if drive.has_motor_on {
                    return Some(drive.refuse(error::COUNT));
                }
                drive.has_motor_on = true;
                drive.finish_later(now + SPIN_UP_TIME);
            }
            0x08 => {
                let time = match (drive.has_motor_on, drive.mode & mode::DOUBLE_SPEED != 0) {
                    (false, _) => 0x1D7B,
                    (true, false) => 0x0D3_8ACA,
                    (true, true) => 0x18A_6076,
                };
                drive.rest();
                drive.notice = Answer::default();
                (drive.position, drive.passed) = (150, 150);
                drive.finish_later(now + time);
                return Some(drive.acknowledge());
            }
            0x09 => {
                let time = if drive.activity == activity::NONE {
                    0x1DF2
                } else {
                    drive.sector_time() * 5 - 0x2_4000 / 2
                };
                if drive.activity == activity::READING && drive.newest == drive.passed {
                    // Reading goes on with the same sector once more.
                    drive.position = drive.passed;
                }
                drive.rest();
                drive.notice = Answer::default();
                drive.announces_sector = false;
                drive.finish_later(now + time);
            }
            0x0A => {
                // A second one is lost while the first one is at work.
                if drive.second == 0x0A {
                    return None;
                }
                return Some(self.init_drive(now));
            }
            0x0B => drive.is_muted = true,
            0x0C => drive.is_muted = false,
            0x0D => [drive.file, drive.channel] = [parameters[0], parameters[1]],
            0x0E => drive.set_mode(parameters[0]),
            0x0F => {
                let content = [drive.status(), drive.mode, 0, drive.file, drive.channel];
                return Some(Answer::new(kind::ACKNOWLEDGE, &content));
            }
            0x10 => {
                let is_possible = drive.has_header
                    && !matches!(drive.activity, activity::SEEKING | activity::PLAYING);
                return Some(if is_possible {
                    Answer::new(kind::ACKNOWLEDGE, &drive.header)
                } else {
                    drive.refuse(error::NOT_NOW)
                });
            }
            0x11 => {
                let place = self.disc_position(self.cdrom.passed);
                return Some(Answer::new(kind::ACKNOWLEDGE, &place));
            }
            0x12 => match parameters[0] {
                0 => return Some(drive.refuse(error::PARAMETER)),
                _ if matches!(drive.activity, activity::READING | activity::PLAYING) => {
                    return Some(drive.refuse(error::NOT_NOW));
                }
                session => {
                    drive.finish_later(now + SPIN_UP_TIME);
                    if session > 1 {
                        drive.second = NO_SUCH_SESSION;
                    }
                }
            },
            0x13 => {
                let [first, last] = [tracks.first(), tracks.last()]
                    .map(|track| track.map_or(1, |track| to_bcd(track.number)));
                return Some(Answer::new(
                    kind::ACKNOWLEDGE,
                    &[drive.status(), first, last],
                ));
            }
            0x14 => {
                let number = from_bcd(parameters[0]);
                let start = match number {
                    Some(0) => Some(disc.image.lead_out()),
                    _ => tracks
                        .iter()
                        .find(|track| Some(u32::from(track.number)) == number)
                        .map(|track| track.start),
                };
                let Some(start) = start else {
                    return Some(drive.refuse(error::PARAMETER));
                };
                let [minute, second, _] = to_msf(start);
                return Some(Answer::new(
                    kind::ACKNOWLEDGE,
                    &[drive.status(), minute, second],
                ));
            }
            0x15 | 0x16 => {
                let position = drive.start_position();
                drive.seek(position, activity::NONE, now);
                drive.finish_later(NEVER);
            }
            0x1A => drive.finish_later(now + ID_TIME),
            0x1E => {
                drive.rest();
                drive.finish_later(now + SPIN_UP_TIME);
            }
            _ => return self.run_command_without_disc(now),
        }
        Some(acknowledge)
    }

    /// Commands that do the same with a disc and without one.
    fn run_command_without_disc(&mut self, now: u64) -> Option<Answer> {
        let drive = &mut self.cdrom;
        let parameters = drive.parameters;
        let acknowledge = drive.acknowledge();
        Some(match drive.command {
            0x01 => {
                drive.was_open = drive.is_open;
                acknowledge
            }
            0x0A => {
                if drive.second == 0x0A {
                    return None;
                }
                self.init_drive(now)
            }
            0x0E => {
                drive.set_mode(parameters[0]);
                acknowledge
            }
            0x0F => Answer::new(
                kind::ACKNOWLEDGE,
                &[drive.status(), drive.mode, 0, drive.file, drive.channel],
            ),
            0x19 => match parameters[0] {
                0x04 => acknowledge,
                0x05 => Answer::new(kind::ACKNOWLEDGE, &[0, 0]),
                0x20 => Answer::new(kind::ACKNOWLEDGE, &[0x97, 0x01, 0x10, 0xC2]),
                0x22 => {
                    let text: &[u8] = match self.region {
                        0 => b"for Japan",
                        1 => b"for U/C",
                        _ => b"for Europe",
                    };
                    Answer::new(kind::ACKNOWLEDGE, text)
                }
                _ => drive.refuse(error::PARAMETER),
            },
            0x1C => {
                drive.rest();
                drive.second = 0;
                drive.second_due = NEVER;
                drive.set_mode(mode::WHOLE_SECTORS);
                acknowledge
            }
            0x1E => {
                drive.finish_later(now + SPIN_UP_TIME);
                acknowledge
            }
            _ => drive.refuse(error::COMMAND),
        })
    }

    fn init_drive(&mut self, now: u64) -> Answer {
        let has_disc = self.discs.current().is_some();
        let drive = &mut self.cdrom;
        drive.rest();
        drive.notice = Answer::default();
        drive.announces_sector = false;
        drive.set_mode(mode::WHOLE_SECTORS);
        drive.is_muted = false;
        drive.has_target = false;
        (drive.position, drive.passed) = (150, 150);
        let mut time = INIT_DELAY + INIT_TIME;
        if has_disc && !drive.is_open && !drive.has_motor_on {
            time += SPIN_UP_TIME;
            drive.has_motor_on = true;
        }
        drive.finish_later(now + time);
        drive.acknowledge()
    }

    /// The second answer to a command.
    pub(crate) fn complete_command(&mut self, command: u8, _now: u64) -> Answer {
        let is_on_data = self.is_data_at(self.cdrom.position);
        let drive = &mut self.cdrom;
        match command {
            0x08 => drive.has_motor_on = false,
            NO_SUCH_SESSION => {
                return Answer::new(
                    kind::ERROR,
                    &[stat::MOTOR | stat::SEEK_ERROR, error::COMMAND],
                );
            }
            0x15 if !is_on_data => {
                let status = drive.status() | stat::SEEK_ERROR;
                return Answer::new(kind::ERROR, &[status, error::SEEK]);
            }
            0x1A => {
                let Some(disc) = self.discs.current() else {
                    return Answer::new(kind::ERROR, &[8, 0x40, 0, 0, 0, 0, 0, 0]);
                };
                if !disc.has_data() {
                    return Answer::new(kind::ERROR, &[0x0A, 0x90, 0, 0, 0, 0, 0, 0]);
                }
                let letter = match (disc.region, self.region) {
                    (Some(DiscRegion::Japan), _) | (None, 0) => b'I',
                    (Some(DiscRegion::America), _) | (None, 1) => b'A',
                    _ => b'E',
                };
                let status = drive.status();
                let content = [status, 0, 0x20, 0, b'S', b'C', b'E', letter];
                return Answer::new(kind::COMPLETE, &content);
            }
            _ => {}
        }
        Answer::new(kind::COMPLETE, &[self.cdrom.status()])
    }

    fn is_data_at(&self, frame: u32) -> bool {
        self.discs
            .current()
            .is_some_and(|disc| disc.image.track_at(frame).is_data)
    }

    /// Track, index, position within the track, and position on the disc.
    fn disc_position(&self, frame: u32) -> [u8; 8] {
        let Some(disc) = self.discs.current() else {
            return [0xFF; 8];
        };
        let is_outside = frame >= disc.image.lead_out();
        let track = disc.image.track_at(frame);
        let (number, start) = if is_outside {
            (0xAA, disc.image.lead_out())
        } else {
            (to_bcd(track.number), track.start)
        };
        let [m, s, f] = to_msf(frame.abs_diff(start));
        let [am, as_, af] = to_msf(frame);
        [number, u8::from(frame >= start), m, s, f, am, as_, af]
    }

    /// The seek is over, or the next sector passes.
    pub(crate) fn turn_disc(&mut self, now: u64) {
        let lead_out = self.discs.lead_out();
        let is_on_data = self.is_data_at(self.cdrom.position);
        let drive = &mut self.cdrom;
        let time = drive.sector_time();
        match drive.activity {
            activity::SEEKING => {
                drive.activity = drive.next_activity;
                drive.next_activity = activity::NONE;
                drive.passed = drive.position;
                if drive.activity != activity::NONE {
                    drive.due = now + time;
                    return;
                }
                drive.due = NEVER;
                drive.second_due = now;
                if drive.second == 0x15 {
                    // Seeking for data ends with reading where the head is.
                    let frame = drive.passed;
                    self.keep_header(frame);
                }
            }
            activity::READING => {
                let frame = drive.position;
                let takes_audio = drive.mode & mode::AUDIO_SECTORS != 0;
                let (bit, reason) = if frame >= lead_out {
                    (stat::SEEK_ERROR, error::SEEK)
                } else if !takes_audio && !is_on_data {
                    (stat::ERROR, error::COMMAND)
                } else {
                    (0, 0)
                };
                if bit != 0 {
                    drive.rest();
                    let status = drive.status() | bit;
                    drive.notify(kind::ERROR, &[status, reason]);
                    return;
                }
                drive.due += time;
                drive.passed = frame;
                drive.position = frame + 1;
                self.receive_sector(frame, now);
            }
            activity::PLAYING => self.play_sector(lead_out, now),
            _ => drive.due = NEVER,
        }
    }

    /// Remembers which sector passed. False for songs, which have no headers.
    fn keep_header(&mut self, frame: u32) -> bool {
        let is_data = self.is_data_at(frame);
        self.cdrom.has_header = is_data;
        if is_data {
            let sector = self.discs.sector(frame);
            self.cdrom.header.copy_from_slice(&sector[12..20]);
        }
        is_data
    }

    /// Hands a sector to the program, or to the sound decoder.
    fn receive_sector(&mut self, frame: u32, now: u64) {
        let is_data = self.keep_header(frame);
        let drive = &mut self.cdrom;
        if is_data {
            let [_, _, _, sector_mode, file, channel, submode, _] = drive.header;
            let is_sound = sector_mode == 2 && submode & 0x44 == 0x44;
            let is_wanted =
                drive.mode & mode::FILTER == 0 || (file, channel) == (drive.file, drive.channel);
            if is_sound && drive.mode & mode::COMPRESSED_AUDIO != 0 && is_wanted {
                self.run_spu(now);
                let sector = self.discs.sector(frame);
                self.spu.cd.push_compressed(sector[19], &sector[24..]);
                return;
            }
            if is_sound && drive.mode & mode::FILTER != 0 {
                return;
            }
        }
        drive.newest = frame;
        let status = drive.status();
        drive.notify(kind::DATA, &[status]);
        drive.announces_sector = true;
    }

    fn play_sector(&mut self, lead_out: u32, now: u64) {
        let frame = self.cdrom.position;
        let report = self.disc_position(frame);
        let last = self.disc_position(self.cdrom.passed);
        let drive = &mut self.cdrom;
        let is_next_track = frame == drive.passed + 1 && report[0] != last[0];
        let is_over = frame >= lead_out;
        if is_over || is_next_track && drive.mode & mode::PAUSE_AT_END != 0 {
            drive.rest();
            drive.position = drive.passed;
            drive.has_motor_on &= !is_over;
            let status = drive.status();
            return drive.notify(kind::END, &[status]);
        }
        drive.due += drive.sector_time();
        drive.passed = frame;
        drive.has_header = false;
        let (is_skipping, mode) = (drive.skip != 0, drive.mode);
        drive.position = (frame + 1).saturating_add_signed(drive.skip);
        if drive.position < 150 {
            drive.position = 150;
            drive.skip = 0;
        }
        // Data makes no sound, and hardly anything is heard of a song while searching.
        let mut peak = 0;
        if !is_skipping && !self.is_data_at(frame) {
            self.run_spu(now);
            let sector = self.discs.sector(frame);
            self.spu
                .cd
                .push_song(sector, mode & mode::DOUBLE_SPEED != 0);
            peak = loudest(sector);
        }
        let drive = &mut self.cdrom;
        let [track, index, m, s, f, am, as_, af] = report;
        if drive.mode & mode::REPORT != 0 && af & 15 == 0 {
            let status = drive.status();
            let [low, high] = peak.to_le_bytes();
            let [minute, second, frame] = if af & 0x10 == 0 {
                [am, as_, af]
            } else {
                [m, s | 0x80, f]
            };
            let content = [status, track, index, minute, second, frame, low, high];
            drive.notify(kind::DATA, &content);
        }
    }
}

/// The highest level of the left side.
fn loudest(sector: &[u8]) -> u16 {
    let levels = sector
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[low, high, _, _]| i16::from_le_bytes([low, high]).unsigned_abs());
    levels.max().unwrap_or(0).min(0x7FFF)
}

impl Cdrom {
    fn set_mode(&mut self, value: u8) {
        self.mode = value;
        if value & mode::KEEP_SIZE == 0 {
            self.has_whole_sectors = value & mode::WHOLE_SECTORS != 0;
        }
    }
}
