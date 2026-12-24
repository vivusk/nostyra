//! The devices around the processor of the 8-bit consoles.

use nostyra_core_kit::{StateCodec, MAX_PORTS};

use super::LINE;
use crate::cartridge8::Memory8;
use crate::pads::*;
use crate::psg::Psg;
use crate::step_buffer::StepBuffer;
use crate::system::System;
use crate::video8::Video8;
use crate::ym2413::Ym2413;
use crate::z80::Z80Bus;

/// Bits of a controller, 0 while pressed: up, down, left, right, 1 and 2.
const PLACES: [(u16, u8); 6] = [
    (PAD_UP, 0x01),
    (PAD_DOWN, 0x02),
    (PAD_LEFT, 0x04),
    (PAD_RIGHT, 0x08),
    (PAD_B, 0x10),
    (PAD_A, 0x20),
];

pub(super) struct Bus8 {
    system: System,
    pub(super) memory: Memory8,
    pub(super) video: Video8,
    pub(super) psg: Psg,
    /// Japanese Master Systems have a second sound chip.
    fm: Option<Box<Ym2413>>,
    pub(super) steps: StepBuffer,
    /// Whether the frontend wants sound.
    pub(super) listening: bool,
    /// Clock at which the current line started.
    pub(super) line_start: i32,
    /// Pressed buttons; with a Master Tap the first four are on it and the fifth
    /// controller is in the second port.
    pads: [u8; 5],
    master_tap: bool,
    /// Which controller the Master Tap shows.
    tap_position: u8,
    start: bool,
    pause: bool,
    /// Port 3F: direction and level of the controller port's output pins.
    io_control: u8,
    column: u8,
    /// Game Gear ports 1 to 5, the link cable.
    link: [u8; 5],

    changed: bool,
    limit: i32,
    /// The video chip has raised an interrupt that the processor does not see yet.
    pub(super) irq_on_its_way: bool,
}

impl Bus8 {
    pub(super) fn new(memory: Memory8, video: Video8, psg: Psg, steps: StepBuffer) -> Self {
        Self {
            system: memory.system(),
            fm: (memory.system() == System::Sms && !memory.export).then(|| Box::new(Ym2413::new())),
            memory,
            video,
            psg,
            steps,
            listening: true,
            line_start: 0,
            pads: [0; 5],
            master_tap: false,
            tap_position: 0,
            start: false,
            pause: false,
            io_control: 0xFF,
            column: 0,
            link: [0x7F, 0xFF, 0, 0xFF, 0],
            changed: false,
            limit: i32::MAX,
            irq_on_its_way: false,
        }
    }

    pub(super) fn reset(&mut self) {
        self.memory.reset();
        // The Master System's start-up program leaves this in memory; some games mind.
        let fill = if self.system == System::Sms { 0xF0 } else { 0 };
        let ram = self.memory.work_ram();
        ram.fill(fill);
        if self.system == System::Sms {
            // What it has written to the port that switches the cartridge on.
            ram[0] = 0xA8;
        }
        self.video = Video8::new(self.system, self.video.pal);
        self.psg.reset();
        if let Some(fm) = &mut self.fm {
            fm.reset();
        }
        self.io_control = 0xFF;
        self.tap_position = 0;
        self.link = [0x7F, 0xFF, 0, 0xFF, 0];
    }

    pub(super) fn sync_fields(&mut self, codec: &mut StateCodec<'_>) {
        macro_rules! fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.$field);)* };
        }
        fields!(tap_position, start, io_control, column, link);
        self.tap_position &= 3;
    }

    pub(super) fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        self.sync_fields(codec);
        self.video.sync(codec);
        self.psg.sync(codec, now);
        if let Some(fm) = &mut self.fm {
            fm.sync(codec, now);
        }
    }

    pub(super) fn set_pads(&mut self, pads: &[u16; MAX_PORTS], master_tap: bool) {
        self.pads = std::array::from_fn(|port| remap(pads[port], &PLACES));
        self.master_tap = master_tap;
        let start = pads[0] & PAD_START != 0;
        self.pause = start && !self.start && self.system != System::GameGear;
        self.start = start;
    }

    /// The Pause button interrupts the program once per press.
    pub(super) fn take_pause(&mut self) -> bool {
        std::mem::take(&mut self.pause)
    }

    pub(super) fn catch_up_sound(&mut self, now: i32) {
        self.psg.run(now, self.listening.then_some(&mut self.steps));
        if let Some(fm) = &mut self.fm {
            fm.run(now, self.listening.then_some(&mut self.steps));
        }
    }

    pub(super) fn rebase_sound(&mut self, clocks: i32) {
        self.psg.rebase(clocks);
        if let Some(fm) = &mut self.fm {
            fm.rebase(clocks);
        }
    }

    fn write_fm(&mut self, port: u8, value: u8, now: i32) {
        let Some(fm) = &mut self.fm else { return };
        let mut out = self.listening.then_some(&mut self.steps);
        match port {
            0xF0 => fm.write_address(value),
            0xF1 => fm.write_data(value, now, out),
            0xF2 => {
                fm.write_select(value, now, out.as_deref_mut());
                let ears = if fm.lets_psg_through() { 0xFF } else { 0 };
                self.psg.write_stereo(ears, now, out);
            }
            _ => {}
        }
    }

    /// The first controller port; with a Master Tap the program walks through four
    /// controllers.
    fn first_port(&self) -> u8 {
        if self.master_tap {
            self.pads[usize::from(self.tap_position)]
        } else {
            self.pads[0]
        }
    }

    /// Levels of the four pins that port 3F can drive: TR and TH of both ports. Pins it
    /// does not drive are high unless a button pulls TR down.
    fn driven(&self, pin: u8, free: bool) -> bool {
        let input = self.io_control >> pin & 1 != 0;
        if input || self.system == System::Sg1000 {
            free
        } else {
            self.io_control >> (pin + 4) & 1 != 0
        }
    }

    fn controllers(&self, second: bool) -> u8 {
        let first = self.first_port();
        let other = self.pads[if self.master_tap { 4 } else { 1 }];
        if !second {
            let mut low = first & 0x3F | other << 6;
            if !self.driven(0, first & 0x20 == 0) {
                low |= 0x20;
            } else {
                low &= !0x20;
            }
            return !low;
        }
        let mut high = other >> 2 & 0xF;
        if !self.driven(2, other & 0x20 == 0) {
            high |= 0x08;
        } else {
            high &= !0x08;
        }
        // Japanese consoles cannot set the TH pins, which games use to tell them apart.
        for (pin, bit) in [(1, 0x40), (3, 0x80)] {
            let output = self.io_control >> pin & 1 == 0;
            if output && !(self.memory.export && self.driven(pin, true)) {
                high |= bit;
            }
        }
        !high
    }

    fn write_io_control(&mut self, value: u8, now: i32) {
        let level = |control: u8, pin: u8| control & 0x11 << pin != 0;
        let old = self.io_control;
        if [1, 3]
            .iter()
            .any(|&pin| !level(old, pin) && level(value, pin))
        {
            self.column = self.column_at(now);
        }
        if self.master_tap && level(old, 1) && !level(value, 1) {
            self.tap_position = (self.tap_position + 1) & 3;
        }
        self.io_control = value;
    }

    /// Horizontal position as the program reads it.
    fn column_at(&self, now: i32) -> u8 {
        let pixel = (now - self.line_start) * 3 / 2;
        let half = (pixel / 2) as u8;
        if half > 0x93 {
            half.wrapping_add(0xE9 - 0x94)
        } else {
            half
        }
    }
}

impl Z80Bus for Bus8 {
    #[inline]
    fn read(&mut self, address: u16, _now: i32) -> u8 {
        self.memory.read(address)
    }

    #[inline]
    fn write(&mut self, address: u16, value: u8, _now: i32) {
        self.changed |= self.memory.write(address, value);
    }

    fn input(&mut self, port: u16, _now: i32) -> u8 {
        let port = port as u8;
        match port {
            0..=6 if self.system == System::GameGear => match port {
                // Start, and whether the console was sold outside Japan.
                0 => u8::from(!self.start) << 7 | u8::from(self.memory.export) << 6,
                1..=5 => self.link[usize::from(port - 1)],
                _ => 0xFF,
            },
            0x40..=0x7F if self.system != System::Sg1000 => {
                self.limit = self.limit.min(self.line_start + LINE);
                if port & 1 == 0 {
                    self.video.line_number(self.video.line)
                } else {
                    self.column
                }
            }
            0x80..=0xBF => {
                if port & 1 == 0 {
                    self.changed = true;
                    self.video.read_data()
                } else {
                    if self.video.status_is_quiet() {
                        self.limit = self.limit.min(self.line_start + LINE);
                    } else {
                        self.changed = true;
                    }
                    self.video.read_status()
                }
            }
            0xC0.. => match &self.fm {
                Some(fm) if port == 0xF2 => fm.select(),
                _ => self.controllers(port & 1 != 0),
            },
            _ => 0xFF,
        }
    }

    fn output(&mut self, port: u16, value: u8, now: i32) {
        self.changed = true;
        let port = port as u8;
        match port {
            0..=6 if self.system == System::GameGear => match port {
                1..=5 => self.link[usize::from(port - 1)] = value,
                6 => {
                    let out = self.listening.then_some(&mut self.steps);
                    self.psg.write_stereo(value, now, out);
                }
                _ => {}
            },
            0..=0x3F if port & 1 != 0 && self.system != System::Sg1000 => {
                self.write_io_control(value, now);
            }
            0x40..=0x7F => {
                let out = self.listening.then_some(&mut self.steps);
                self.psg.write(value, now, out);
            }
            0x80..=0xBF => {
                if port & 1 == 0 {
                    self.video.write_data(value, now - self.line_start);
                } else {
                    self.video.write_control(value, now - self.line_start);
                }
            }
            0xF0..=0xF2 => self.write_fm(port, value, now),
            _ => {}
        }
    }

    #[inline]
    fn irq(&self) -> bool {
        self.video.irq() && !self.irq_on_its_way
    }

    fn start_watch(&mut self) {
        self.changed = false;
        self.limit = i32::MAX;
    }

    fn stable_until(&self) -> Option<i32> {
        (!self.changed).then_some(self.limit)
    }
}
