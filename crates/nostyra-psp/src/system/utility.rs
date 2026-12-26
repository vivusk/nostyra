//! The rest: the pad, power, dialogs, the drive, modules, and libraries for films and music
//! that do nothing yet but say so in the right way.

use super::{errors, object, status, wait, Dialog, Wait, THREADS};
use crate::clock::{half_cycle, MICROSECOND};
use crate::console::Console;
use crate::cpu::reg;

pub fn nothing(_: &mut Console) -> u32 {
    0
}

pub fn one(_: &mut Console) -> u32 {
    1
}

// The pad.

impl Console {
    /// Writes what is pressed, as often as the program wants it.
    pub fn write_pad(&mut self, to: u32, count: u32, is_negative: bool) {
        let time = (self.clock / MICROSECOND) as u32;
        let [buttons, stick] = self.kernel.pad;
        let buttons = if is_negative { !buttons } else { buttons };
        for i in 0..count.min(64) {
            let to = to + 16 * i;
            self.write_word(to, time);
            self.write_word(to + 4, buttons);
            self.write_word(to + 8, stick);
            self.write_word(to + 12, 0);
        }
    }

    fn read_pad(&mut self, is_negative: bool) -> u32 {
        let (to, count) = (self.a(0), self.a(1));
        if std::mem::take(&mut self.kernel.has_new_pad) {
            self.write_pad(to, count, is_negative);
            return count.min(1);
        }
        self.sleep(Wait {
            kind: wait::PAD,
            wanted: [to, count, is_negative.into()],
            ..Wait::default()
        })
    }

    pub fn set_speed(&mut self, megahertz: u32, bus: u32) {
        self.kernel.megahertz = [megahertz.clamp(1, 333), bus.clamp(1, 166)];
        self.half_cycle = half_cycle(self.kernel.megahertz[0]);
    }
}

pub fn read_pad(c: &mut Console) -> u32 {
    c.read_pad(false)
}

pub fn read_pad_negative(c: &mut Console) -> u32 {
    c.read_pad(true)
}

pub fn peek_pad(c: &mut Console) -> u32 {
    c.write_pad(c.a(0), c.a(1), false);
    c.a(1)
}

pub fn peek_pad_negative(c: &mut Console) -> u32 {
    c.write_pad(c.a(0), c.a(1), true);
    c.a(1)
}

/// Which buttons have changed since the last time.
pub fn latch(c: &mut Console) -> u32 {
    let to = c.a(0);
    let now = c.kernel.pad[0];
    let before = std::mem::replace(&mut c.kernel.pad_before, now);
    for (i, value) in [now & !before, !now & before, now, !now]
        .into_iter()
        .enumerate()
    {
        c.write_word(to + 4 * i as u32, value);
    }
    1
}

// Power.

pub fn set_clock(c: &mut Console) -> u32 {
    c.set_speed(c.a(1), c.a(2));
    0
}

pub fn set_cpu_clock(c: &mut Console) -> u32 {
    c.set_speed(c.a(0), c.kernel.megahertz[1]);
    0
}

pub fn set_bus_clock(c: &mut Console) -> u32 {
    c.set_speed(c.kernel.megahertz[0], c.a(0));
    0
}

pub fn cpu_clock(c: &mut Console) -> u32 {
    c.kernel.megahertz[0]
}

pub fn bus_clock(c: &mut Console) -> u32 {
    c.kernel.megahertz[1]
}

fn float(c: &mut Console, value: u32) -> u32 {
    c.cpu.f[0] = (value as f32).to_bits();
    value
}

pub fn cpu_clock_float(c: &mut Console) -> u32 {
    float(c, c.kernel.megahertz[0])
}

pub fn bus_clock_float(c: &mut Console) -> u32 {
    float(c, c.kernel.megahertz[1])
}

pub fn main_clock(c: &mut Console) -> u32 {
    c.kernel.megahertz[0].max(222)
}

pub fn main_clock_float(c: &mut Console) -> u32 {
    float(c, c.kernel.megahertz[0].max(222))
}

pub fn battery(_: &mut Console) -> u32 {
    100
}

/// The console tells its callback at once how it is: full, and with a cable.
pub fn register_power_callback(c: &mut Console) -> u32 {
    let callback = c.a(1);
    c.notify(callback, 0x1000 | 0x80 | 100);
    0
}

// Caches and memory.

pub fn copy_memory(c: &mut Console) -> u32 {
    let (to, from, size) = (c.a(0), c.a(1), c.a(2));
    let bytes = c.read_bytes(from, size as usize);
    c.write_bytes(to, &bytes);
    to
}

pub fn copy_by_controller(c: &mut Console) -> u32 {
    copy_memory(c);
    0
}

pub fn set_memory(c: &mut Console) -> u32 {
    let (to, value, size) = (c.a(0), c.a(1), c.a(2));
    c.fill(to, size, value as u8);
    to
}

/// 2026-01-01, 00:00. The machine has no other clock, so every start is the same.
const START: u64 = 1_767_225_600;

fn seconds(c: &Console) -> u64 {
    START + c.clock / crate::clock::SECOND
}

pub fn libc_time(c: &mut Console) -> u32 {
    let (to, now) = (c.a(0), seconds(c) as u32);
    if to != 0 {
        c.write_word(to, now);
    }
    now
}

pub fn libc_clock(c: &mut Console) -> u32 {
    (c.clock / MICROSECOND) as u32
}

pub fn time_of_day(c: &mut Console) -> u32 {
    let to = c.a(0);
    let rest = c.clock / MICROSECOND % 1_000_000;
    if to != 0 {
        c.write_word(to, seconds(c) as u32);
        c.write_word(to + 4, rest as u32);
    }
    0
}

/// Days from year 1 to 1970.
const DAYS: u64 = 719_162;

pub fn current_tick(c: &mut Console) -> u32 {
    let to = c.a(0);
    let ticks = (DAYS * 86_400 + START) * 1_000_000 + c.clock / MICROSECOND;
    c.write_long(to, ticks);
    0
}

pub fn tick_resolution(_: &mut Console) -> u32 {
    1_000_000
}

/// A date: year, month, day, hour, minute, second as shorts, then microseconds.
pub fn current_date(c: &mut Console) -> u32 {
    let to = c.a(0);
    let seconds = seconds(c);
    // From the first of March of year 0 on, a leap day is the last day of its year.
    let days = seconds / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    let rest = seconds % 86_400;
    let values = [year, month, date, rest / 3600, rest / 60 % 60, rest % 60];
    for (i, value) in values.into_iter().enumerate() {
        c.write_bytes(to + 2 * i as u32, &(value as u16).to_le_bytes());
    }
    c.write_word(to + 12, (c.clock / MICROSECOND % 1_000_000) as u32);
    0
}

// Modules.

/// Libraries from the disc, which the system has itself.
pub fn load_module(c: &mut Console) -> u32 {
    let uid = c.kernel.add(object::MODULE, [0; 32], [0; 6]);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn start_module(c: &mut Console) -> u32 {
    let result = c.a(3);
    if result != 0 {
        c.write_word(result, 0);
    }
    c.a(0)
}

pub fn unload_module(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel.remove(object::MODULE, uid);
    0
}

/// The number of the program itself.
pub const PROGRAM: u32 = 0x40;

pub fn module_id(_: &mut Console) -> u32 {
    PROGRAM
}

pub fn exit_game(c: &mut Console) -> u32 {
    for thread in &mut c.kernel.threads {
        thread.status = status::FREE;
        thread.uid = 0;
    }
    c.kernel.current = THREADS as u32;
    c.say("The program has ended.");
    0
}

// The drive.

/// There is a disc, it is ready, and it can be read.
const DRIVE: u32 = 0x32;

pub fn drive_state(_: &mut Console) -> u32 {
    DRIVE
}

pub fn register_drive_callback(c: &mut Console) -> u32 {
    c.kernel.umd_callback = c.a(0);
    0
}

pub fn activate_drive(c: &mut Console) -> u32 {
    let callback = c.kernel.umd_callback;
    if callback != 0 {
        c.notify(callback, DRIVE);
    }
    0
}

pub fn disc_info(c: &mut Console) -> u32 {
    let to = c.a(0);
    c.write_word(to + 4, 0x10);
    0
}

// Dialogs. A state goes on by one each time that the program asks for it.

mod step {
    pub const NONE: u32 = 0;
    pub const BEGINS: u32 = 1;
    pub const RUNS: u32 = 2;
    pub const IS_DONE: u32 = 3;
    pub const ENDS: u32 = 4;
}

fn ask(dialog: &mut Dialog) -> u32 {
    let now = dialog.status;
    dialog.status = match now {
        step::BEGINS => step::RUNS,
        step::ENDS => step::NONE,
        _ => now,
    };
    now
}

pub fn start_savedata(c: &mut Console) -> u32 {
    let parameters = c.a(0);
    c.kernel.savedata = Dialog {
        status: step::BEGINS,
        parameters,
        left: 2,
    };
    0
}

pub fn savedata_state(c: &mut Console) -> u32 {
    ask(&mut c.kernel.savedata)
}

/// Saved games come later. Until then there are none, and saving works without doing
/// anything.
pub fn update_savedata(c: &mut Console) -> u32 {
    let dialog = &mut c.kernel.savedata;
    if dialog.status != step::RUNS {
        return 0;
    }
    dialog.left = dialog.left.saturating_sub(1);
    if dialog.left == 0 {
        dialog.status = step::IS_DONE;
        let parameters = dialog.parameters;
        let mode = c.read_word(parameters + 48);
        let result = match mode {
            // Loading, in its several ways.
            0 | 2 | 4 | 6 | 15 | 16 => errors::NO_DATA_TO_LOAD,
            8 | 11 | 12 | 22 => errors::NO_DATA_FOR_LIST,
            _ => 0,
        };
        c.say(&format!("Savedata in mode {mode}: {result:#x}"));
        c.write_word(parameters + 28, result);
    }
    0
}

pub fn end_savedata(c: &mut Console) -> u32 {
    c.kernel.savedata.status = step::ENDS;
    0
}

pub fn start_message(c: &mut Console) -> u32 {
    let parameters = c.a(0);
    c.kernel.message = Dialog {
        status: step::BEGINS,
        parameters,
        left: 2,
    };
    let text = c.read_text(parameters + 60, 512);
    c.say(&format!("Message: {text}"));
    0
}

pub fn message_state(c: &mut Console) -> u32 {
    ask(&mut c.kernel.message)
}

/// Every question is answered with yes.
pub fn update_message(c: &mut Console) -> u32 {
    let dialog = &mut c.kernel.message;
    if dialog.status == step::RUNS {
        dialog.left = dialog.left.saturating_sub(1);
        if dialog.left == 0 {
            dialog.status = step::IS_DONE;
            let parameters = dialog.parameters;
            c.write_word(parameters + 28, 0);
            c.write_word(parameters + 576, 1);
        }
    }
    0
}

pub fn end_message(c: &mut Console) -> u32 {
    c.kernel.message.status = step::ENDS;
    0
}

/// Settings of the console: English, the cross for yes, and so on.
pub fn system_number(c: &mut Console) -> u32 {
    let (which, to) = (c.a(0), c.a(1));
    let value = match which {
        8 => 1,
        9 => 1,
        _ => 0,
    };
    c.write_word(to, value);
    0
}

pub fn system_text(c: &mut Console) -> u32 {
    let to = c.a(1);
    c.write_bytes(to, b"Nostyra\0");
    0
}

// Films. There is nothing in them for now, so that programs go on without.

const NO_FILM_DATA: u32 = 0x8061_8001;

pub fn film_memory(_: &mut Console) -> u32 {
    0x1_0000
}

pub fn create_film(c: &mut Console) -> u32 {
    let (to, data, ringbuffer) = (c.a(0), c.a(1), c.a(3));
    c.write_word(to, data + 0x30);
    if ringbuffer != 0 {
        c.write_word(ringbuffer + 44, to);
    }
    0
}

pub fn ringbuffer_memory(c: &mut Console) -> u32 {
    c.a(0).wrapping_mul(104 + 2048)
}

pub fn create_ringbuffer(c: &mut Console) -> u32 {
    let [to, packets, data, size, callback, argument] = [0, 1, 2, 3, 4, 5].map(|i| c.a(i));
    let values = [
        packets,
        0,
        0,
        0,
        2048,
        data,
        callback,
        argument,
        data + size,
        0,
        0,
    ];
    for (i, value) in values.into_iter().enumerate() {
        c.write_word(to + 4 * i as u32, value);
    }
    0
}

pub fn ringbuffer_room(c: &mut Console) -> u32 {
    c.read_word(c.a(0))
}

pub fn no_film_data(_: &mut Console) -> u32 {
    NO_FILM_DATA
}

pub fn register_stream(c: &mut Console) -> u32 {
    c.kernel.new_uid()
}

pub fn film_buffer(_: &mut Console) -> u32 {
    1
}

pub fn film_sizes(c: &mut Console) -> u32 {
    let (size, output) = (c.a(1), c.a(2));
    c.write_word(size, 2112);
    c.write_word(output, 8192);
    0
}

pub fn film_offset(c: &mut Console) -> u32 {
    let to = c.a(2);
    c.write_word(to, 0);
    // This is no film that it knows.
    0x8061_FE00 | 0x01FE
}

// Music in ATRAC3.

pub fn open_music(_: &mut Console) -> u32 {
    0
}

/// The end of the piece, right away.
pub fn decode_music(c: &mut Console) -> u32 {
    let [count, end, rest] = [2, 3, 4].map(|i| c.a(i));
    for (to, value) in [(count, 0), (end, 1), (rest, u32::MAX)] {
        if to != 0 {
            c.write_word(to, value);
        }
    }
    0x8063_0024
}

pub fn music_length(c: &mut Console) -> u32 {
    let to = [1, 2, 3].map(|i| c.a(i));
    for (to, value) in to.into_iter().zip([0, u32::MAX, u32::MAX]) {
        if to != 0 {
            c.write_word(to, value);
        }
    }
    0
}

pub fn no_music_error(c: &mut Console) -> u32 {
    let to = c.a(1);
    if to != 0 {
        c.write_word(to, 0);
    }
    0
}

/// Prints a text for whoever wrote the program.
pub fn print(c: &mut Console) -> u32 {
    let text = c.read_text(c.a(0), 256);
    c.say(&text);
    0
}

pub fn random(c: &mut Console) -> u32 {
    let place = c.a(0);
    let state = c
        .read_word(place)
        .wrapping_mul(1_664_525)
        .wrapping_add(1_013_904_223);
    c.write_word(place, state);
    c.cpu.r[reg::V1] = 0;
    state ^ state >> 16
}

/// Of the system: 6.60.
pub fn version(_: &mut Console) -> u32 {
    0x0606_0010
}
