//! The CD drive as the program sees it: registers, interrupts, and the disc that turns.
//! What the commands do is in `cdrom_commands`.
//!
//! The drive's own processor has at most one interrupt out at a time. Behind it wait the
//! end of a long command, one report of new data, and a new command, in this order.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::disc::NO_SECTOR;
use crate::dma::{channel, NEVER};
use crate::interrupts::line;

/// Processor cycles from one sector to the next at normal speed.
pub const SECTOR_TIME: u64 = 451_584;
/// From writing a command to its answer. The real drive looks for commands now and then;
/// this is the average.
const COMMAND_TIME: u64 = 0xC4E1;
const COMMAND_TIME_STOPPED: u64 = 0x5CF4;
/// Between taking one interrupt and the next one.
const PAUSE_TIME: u64 = 0x800;
/// The tracks are looked up again after the lid was closed.
const LOOK_UP_TIME: u64 = 33_868_800 * 3 / 2;

/// Kinds of interrupts.
pub mod kind {
    pub const DATA: u8 = 1;
    pub const COMPLETE: u8 = 2;
    pub const ACKNOWLEDGE: u8 = 3;
    pub const END: u8 = 4;
    pub const ERROR: u8 = 5;
}

/// Bits of the first byte of almost every answer.
pub mod stat {
    pub const ERROR: u8 = 1;
    pub const MOTOR: u8 = 2;
    pub const SEEK_ERROR: u8 = 4;
    pub const ID_ERROR: u8 = 8;
    pub const OPEN: u8 = 0x10;
    pub const READING: u8 = 0x20;
    pub const SEEKING: u8 = 0x40;
    pub const PLAYING: u8 = 0x80;
}

/// Bits of the mode.
pub mod mode {
    pub const AUDIO_SECTORS: u8 = 1;
    pub const PAUSE_AT_END: u8 = 2;
    pub const REPORT: u8 = 4;
    pub const FILTER: u8 = 8;
    pub const KEEP_SIZE: u8 = 0x10;
    pub const WHOLE_SECTORS: u8 = 0x20;
    pub const COMPRESSED_AUDIO: u8 = 0x40;
    pub const DOUBLE_SPEED: u8 = 0x80;
}

/// What the drive is doing.
pub mod activity {
    pub const NONE: u8 = 0;
    pub const SEEKING: u8 = 1;
    pub const READING: u8 = 2;
    pub const PLAYING: u8 = 3;
}

/// An interrupt with the bytes that come with it. Kind 0: none.
#[derive(Default, Clone, Copy)]
pub struct Answer {
    pub kind: u8,
    pub bytes: [u8; 16],
    pub length: u8,
}
state_fields!(Answer: kind, bytes, length);

impl Answer {
    pub fn new(kind: u8, content: &[u8]) -> Self {
        let mut bytes = [0; 16];
        let length = content.len().min(16);
        bytes[..length].copy_from_slice(&content[..length]);
        Self {
            kind,
            bytes,
            length: length as u8,
        }
    }
}

pub struct Cdrom {
    bank: u8,
    pub parameters: [u8; 16],
    pub parameter_count: u8,
    result: Answer,
    result_at: u8,
    /// Kind of the interrupt that the program has not taken yet, or 0.
    raised: u8,
    enabled: u8,
    /// No further interrupt before this time.
    ready_at: u64,
    pub command: u8,
    command_due: u64,
    /// A command whose second answer is still to come, and when.
    pub second: u8,
    pub second_due: u64,
    /// News about data, a song or the lid.
    pub notice: Answer,
    /// The notice announces the sector `newest`.
    pub announces_sector: bool,

    pub activity: u8,
    /// What starts at the end of the seek.
    pub next_activity: u8,
    /// The next sector, or the end of the seek.
    pub due: u64,
    /// The sector that comes next, as frames from the start of the disc.
    pub position: u32,
    /// The sector that was under the head last.
    pub passed: u32,
    pub target: u32,
    pub has_target: bool,
    /// Sectors skipped per sector played.
    pub skip: i32,

    pub has_motor_on: bool,
    pub is_open: bool,
    /// The lid was open since the program asked last.
    pub was_open: bool,
    /// Until then the drive does not know the disc.
    pub known_at: u64,
    pub mode: u8,
    pub has_whole_sectors: bool,
    pub file: u8,
    pub channel: u8,
    pub is_muted: bool,
    /// Header and subheader of the last data sector.
    pub header: [u8; 8],
    pub has_header: bool,

    /// Frames of the sectors that are on their way to the program.
    pub newest: u32,
    announced: u32,
    loaded: u32,
    /// Position within the loaded sector.
    loaded_at: u32,
    loaded_whole: bool,
    wants_data: bool,
    /// The announced sector was not asked for yet.
    is_fresh: bool,

    /// Left to left, left to right, right to right, right to left: as written, and in use.
    volumes: [u8; 4],
    volume: [u8; 4],
    mutes_compressed: bool,
}
state_fields!(Cdrom:
    bank, parameters, parameter_count, result, result_at, raised, enabled, ready_at, command,
    command_due, second, second_due, notice, announces_sector, activity, next_activity, due,
    position, passed, target, has_target, skip, has_motor_on, is_open, was_open, known_at,
    mode, has_whole_sectors, file, channel, is_muted, header, has_header, newest, announced,
    loaded, loaded_at, loaded_whole, wants_data, is_fresh, volumes, volume, mutes_compressed,
);

impl Cdrom {
    /// As the BIOS leaves it: the disc turns, and its tracks are known.
    pub fn new(has_disc: bool) -> Self {
        Self {
            bank: 0,
            parameters: [0; 16],
            parameter_count: 0,
            result: Answer::default(),
            result_at: 0,
            raised: 0,
            enabled: 0x1F,
            ready_at: 0,
            command: 0,
            command_due: NEVER,
            second: 0,
            second_due: NEVER,
            notice: Answer::default(),
            announces_sector: false,
            activity: activity::NONE,
            next_activity: activity::NONE,
            due: NEVER,
            position: 150,
            passed: 150,
            target: 150,
            has_target: false,
            skip: 0,
            has_motor_on: has_disc,
            is_open: false,
            was_open: false,
            known_at: 0,
            mode: mode::WHOLE_SECTORS,
            has_whole_sectors: true,
            file: 0,
            channel: 0,
            is_muted: false,
            header: [0; 8],
            has_header: false,
            newest: NO_SECTOR,
            announced: NO_SECTOR,
            loaded: NO_SECTOR,
            loaded_at: 0,
            loaded_whole: false,
            wants_data: false,
            is_fresh: false,
            volumes: [0x80, 0, 0x80, 0],
            volume: [0x80, 0, 0x80, 0],
            mutes_compressed: false,
        }
    }

    /// When the drive has something to do.
    pub fn next(&self) -> u64 {
        if self.raised != 0 {
            return self.due;
        }
        let answer = if self.notice.kind != 0 {
            0
        } else {
            self.second_due.min(self.command_due)
        };
        self.due.min(answer.max(self.ready_at))
    }

    pub fn status(&self) -> u8 {
        let doing = match self.activity {
            activity::SEEKING => stat::SEEKING,
            activity::READING => stat::READING,
            activity::PLAYING => stat::PLAYING,
            _ => 0,
        };
        let flag = |is_set: bool, bit| if is_set { bit } else { 0 };
        doing
            | flag(self.was_open, stat::OPEN)
            | flag(self.has_motor_on, stat::MOTOR)
            | flag(self.mode & mode::KEEP_SIZE != 0, stat::ID_ERROR)
    }

    pub fn sector_time(&self) -> u64 {
        if self.mode & mode::DOUBLE_SPEED != 0 {
            SECTOR_TIME / 2
        } else {
            SECTOR_TIME
        }
    }

    /// Stops whatever goes on.
    pub fn rest(&mut self) {
        self.activity = activity::NONE;
        self.next_activity = activity::NONE;
        self.due = NEVER;
        self.skip = 0;
    }

    pub fn notify(&mut self, kind: u8, content: &[u8]) {
        self.notice = Answer::new(kind, content);
        self.announces_sector = false;
    }

    pub fn has_data(&self) -> bool {
        self.wants_data && self.loaded != NO_SECTOR && self.loaded_at < self.data_length()
    }

    fn data_length(&self) -> u32 {
        if self.loaded_whole {
            0x924
        } else {
            0x800
        }
    }

    fn drop_data(&mut self) {
        self.loaded = NO_SECTOR;
        self.loaded_at = 0;
    }

    /// The disc is gone, and with it everything that was read from it.
    fn forget_sectors(&mut self) {
        self.drop_data();
        self.newest = NO_SECTOR;
        self.announced = NO_SECTOR;
        self.has_header = false;
        self.is_fresh = false;
    }

    /// The time of the next sector, to bring a damaged one back into reach.
    pub fn times(&mut self) -> [&mut u64; 1] {
        [&mut self.due]
    }

    /// The same for the answers that are under way.
    pub fn answer_times(&mut self) -> [&mut u64; 2] {
        [&mut self.command_due, &mut self.second_due]
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, clock: u64) {
        self.bank &= 3;
        self.parameter_count = self.parameter_count.min(16);
        self.result.length = self.result.length.min(16);
        self.result_at &= 15;
        self.raised &= 7;
        self.notice.kind &= 7;
        self.notice.length = self.notice.length.min(16);
        self.activity &= 3;
        self.next_activity &= 3;
        if matches!(self.activity, activity::NONE) {
            self.due = NEVER;
        }
        self.skip = self.skip.clamp(-20, 20);
        self.loaded_at = self.loaded_at.min(0x924);
        self.ready_at = self.ready_at.min(clock + PAUSE_TIME);
    }
}

impl Console {
    pub(crate) fn read_cdrom(&mut self, address: u32, bytes: u32, now: u64) -> u32 {
        if address & 3 == 0 && self.spu.cd.is_decoding() {
            self.run_spu(now);
        }
        match address & 3 {
            2 => (0..bytes).fold(0, |value, i| {
                value | u32::from(self.next_data_byte()) << (8 * i)
            }),
            // The port is one byte wide; larger reads get the byte again.
            register => {
                let value = self.read_cdrom_register(register);
                u32::from_le_bytes([value; 4])
            }
        }
    }

    fn read_cdrom_register(&mut self, register: u32) -> u8 {
        let has_data = self.cdrom.has_data();
        let is_decoding = self.spu.cd.is_decoding();
        let drive = &mut self.cdrom;
        let flag = |is_set: bool, bit: u8| u8::from(is_set) << bit;
        match register {
            0 => {
                drive.bank
                    | flag(is_decoding, 2)
                    | flag(drive.parameter_count == 0, 3)
                    | flag(drive.parameter_count < 16, 4)
                    | flag(drive.result_at < drive.result.length, 5)
                    | flag(has_data, 6)
                    | flag(drive.command_due != NEVER, 7)
            }
            1 => {
                let value = drive.result.bytes[usize::from(drive.result_at & 15)];
                drive.result_at = (drive.result_at + 1) & 15;
                if drive.result_at == 0 {
                    // From here on the same bytes again, but nothing new.
                    drive.result.length = 0;
                }
                value
            }
            _ if drive.bank & 1 == 0 => drive.enabled | 0xE0,
            _ => drive.raised | 0xE0,
        }
    }

    pub(crate) fn write_cdrom(&mut self, address: u32, value: u8, now: u64) {
        let drive = &mut self.cdrom;
        match (address & 3, drive.bank) {
            (0, _) => drive.bank = value & 3,
            (1, 0) => {
                drive.command = value;
                drive.command_due = now
                    + if drive.has_motor_on {
                        COMMAND_TIME
                    } else {
                        COMMAND_TIME_STOPPED
                    };
            }
            (2, 0) => {
                if let Some(slot) = drive.parameters.get_mut(usize::from(drive.parameter_count)) {
                    *slot = value;
                    drive.parameter_count += 1;
                }
            }
            (3, 0) => {
                let had = std::mem::replace(&mut drive.wants_data, value & 0x80 != 0);
                if !drive.wants_data {
                    drive.drop_data();
                } else if drive.loaded == NO_SECTOR && !had || !drive.has_data() && drive.is_fresh {
                    drive.loaded = drive.announced;
                    drive.loaded_at = 0;
                    drive.loaded_whole = drive.has_whole_sectors;
                    drive.is_fresh = false;
                    self.serve_dma(channel::CDROM, now);
                }
            }
            (2, 1) => {
                let was = drive.raised & drive.enabled;
                drive.enabled = value & 0x1F;
                if was == 0 && drive.raised & drive.enabled != 0 {
                    self.interrupts.request(line::CDROM);
                }
            }
            // Bit 5 ends sound that the program itself sent to the decoder: nobody does. Sound
            // from the disc goes on; only the drive's own processor can end it.
            (3, 1) if value & 0x80 != 0 => self.reset_decoder(now),
            (3, 1) => {
                if value & 0x40 != 0 {
                    drive.parameter_count = 0;
                }
                if drive.raised != 0 {
                    drive.raised &= !value;
                    if drive.raised == 0 {
                        drive.ready_at = now + PAUSE_TIME;
                    }
                }
            }
            (2, 2) => drive.volumes[0] = value,
            (3, 2) => drive.volumes[1] = value,
            (1, 3) => drive.volumes[2] = value,
            (2, 3) => drive.volumes[3] = value,
            (3, 3) => {
                drive.mutes_compressed = value & 1 != 0;
                if value & 0x20 != 0 {
                    drive.volume = drive.volumes;
                }
                self.update_cd_volume(now);
            }
            // Sound that programs send to the decoder: nobody does.
            _ => {}
        }
    }

    /// Everything on its way through the decoder chip is lost. What the drive is doing goes on,
    /// and so do the volumes and the interrupt mask: nobody has documented their fate.
    fn reset_decoder(&mut self, now: u64) {
        self.run_spu(now);
        self.spu.cd.stop_compressed();
        let drive = &mut self.cdrom;
        drive.parameter_count = 0;
        drive.command_due = NEVER;
        drive.result = Answer::default();
        drive.result_at = 0;
        drive.wants_data = false;
        drive.drop_data();
        if drive.raised != 0 {
            drive.raised = 0;
            drive.ready_at = now + PAUSE_TIME;
        }
    }

    pub(crate) fn next_data_byte(&mut self) -> u8 {
        let drive = &mut self.cdrom;
        let frame = drive.loaded;
        if !drive.wants_data || drive.loaded == NO_SECTOR {
            return 0;
        }
        let length = drive.data_length();
        let at = if drive.loaded_at < length {
            drive.loaded_at += 1;
            drive.loaded_at - 1
        } else if drive.loaded_whole {
            length - 4
        } else {
            length - 8
        };
        let is_whole = drive.loaded_whole;
        let sector = self.discs.sector(frame);
        let start = if is_whole {
            12
        } else if sector[15] == 1 {
            16
        } else {
            24
        };
        sector[start + at as usize]
    }

    /// Everything that the drive has to do at `now`.
    pub(crate) fn run_cdrom(&mut self, now: u64) {
        if self.cdrom.due <= now {
            self.turn_disc(now);
        }
        let drive = &mut self.cdrom;
        if drive.raised != 0 || drive.ready_at > now {
            return;
        }
        if drive.second_due <= now {
            drive.second_due = NEVER;
            let command = std::mem::take(&mut drive.second);
            let answer = self.complete_command(command, now);
            self.raise_cdrom(answer);
        } else if drive.notice.kind != 0 {
            let answer = std::mem::take(&mut drive.notice);
            if std::mem::take(&mut drive.announces_sector) {
                drive.announced = drive.newest;
                drive.is_fresh = true;
            }
            self.raise_cdrom(answer);
        } else if drive.command_due <= now {
            drive.command_due = NEVER;
            let answer = self.run_command(now);
            self.cdrom.parameter_count = 0;
            self.update_cd_volume(now);
            if let Some(answer) = answer {
                self.raise_cdrom(answer);
            }
        }
    }

    /// Tells the SPU how loud the disc is.
    fn update_cd_volume(&mut self, now: u64) {
        let drive = &self.cdrom;
        let volume = if drive.is_muted { [0; 4] } else { drive.volume };
        let mutes_compressed = drive.mutes_compressed;
        let cd = &self.spu.cd;
        if (volume, mutes_compressed) != (cd.volume, cd.mutes_compressed) {
            self.run_spu(now);
            self.spu.cd.volume = volume;
            self.spu.cd.mutes_compressed = mutes_compressed;
        }
    }

    fn raise_cdrom(&mut self, answer: Answer) {
        let drive = &mut self.cdrom;
        drive.result = answer;
        drive.result_at = 0;
        drive.raised = answer.kind;
        if drive.raised & drive.enabled != 0 {
            self.interrupts.request(line::CDROM);
        }
    }

    /// The user opens or closes the lid.
    pub(crate) fn set_lid(&mut self, open: bool) {
        let drive = &mut self.cdrom;
        if open == drive.is_open {
            return;
        }
        drive.is_open = open;
        if open {
            drive.was_open = true;
            drive.has_motor_on = false;
            drive.rest();
            drive.second = 0;
            drive.second_due = NEVER;
            drive.has_target = false;
            drive.forget_sectors();
            drive.notify(kind::ERROR, &[stat::OPEN | stat::ERROR, 8]);
        } else {
            let has_disc = self.discs.current().is_some();
            drive.has_motor_on = has_disc;
            drive.position = 150;
            drive.passed = 150;
            drive.known_at = self.clock + LOOK_UP_TIME;
        }
        self.schedule();
    }

    pub(crate) fn repair_cdrom(&mut self) {
        let clock = self.clock;
        self.cdrom.repair(clock);
        self.cdrom.known_at = self.cdrom.known_at.min(clock + LOOK_UP_TIME);
    }
}
