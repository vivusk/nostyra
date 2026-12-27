//! Registers of the devices at 0x0C00_0000: video timing, drive, controllers, interrupts.

use crate::console::{Console, Event};
use crate::model::Model;
use crate::tray::{COVER, OPEN_ERROR};
use nostyra_core_kit::state_codec::{StateCodec, StateItem};

/// Where the devices begin, by the low 16 bits of the address.
const PE: u32 = 0x1000;
const VI: u32 = 0x2000;
const PI: u32 = 0x3000;
const DSP: u32 = 0x5000;
const DI: u32 = 0x6000;
const SI: u32 = 0x6400;
/// For the first controller, and eight bits lower for each one after it: its answer was
/// not read yet, and nobody answered.
const PAD_NEW: u32 = 0x2000_0000;
const PAD_SILENT: u32 = 0x0800_0000;
const ALL_NEW: u32 = 0x2020_2020;
/// What a controller port says when nobody answers.
const NO_ANSWER: u32 = 0x8000_0000;
const EXI: u32 = 0x6800;
pub const AI: u32 = 0x6C00;

/// Bits of the processor interface's list of interrupts.
pub mod cause {
    pub const DISC: u32 = 1 << 2;
    pub const SERIAL: u32 = 1 << 3;
    pub const EXPANSION: u32 = 1 << 4;
    pub const AUDIO: u32 = 1 << 5;
    pub const DSP: u32 = 1 << 6;
    pub const VIDEO: u32 = 1 << 8;
    pub const TOKEN: u32 = 1 << 9;
    pub const FINISH: u32 = 1 << 10;
    pub const COMMANDS: u32 = 1 << 11;
    pub const WII: u32 = 1 << 14;
}

/// Bytes the drive delivers in a second.
const DISC_SPEED: u64 = 8_000_000;

#[derive(Clone, Copy)]
pub struct Pad {
    pub plugged: bool,
    /// Start, Y, X, B, A, L, R, Z, up, down, right, left from bit 12 on as in the
    /// controller's answer.
    pub buttons: u16,
    pub stick: [u8; 2],
    pub c_stick: [u8; 2],
    pub triggers: [u8; 2],
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            plugged: false,
            buttons: 0,
            stick: [128; 2],
            c_stick: [128; 2],
            triggers: [0; 2],
        }
    }
}

pub struct Hw {
    pub model: Model,
    /// Every 16-bit register, as last written.
    pub regs: Vec<u16>,
    pub decrementer_due: bool,
    /// The line being drawn, from 1 to `lines`.
    line: u32,
    pub pads: [Pad; 4],
}

impl Default for Hw {
    fn default() -> Self {
        Self::of(Model::GameCube)
    }
}

impl StateItem for Hw {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for register in &mut self.regs {
            codec.item(register);
        }
        codec.item(&mut self.decrementer_due);
        codec.item(&mut self.line);
        self.line = self.line.clamp(1, 625);
    }
}

impl Hw {
    pub fn of(model: Model) -> Self {
        Self {
            model,
            regs: vec![0; 0x4000],
            decrementer_due: false,
            line: 1,
            pads: std::array::from_fn(|i| Pad {
                plugged: i == 0,
                ..Pad::default()
            }),
        }
    }

    pub fn get(&self, at: u32) -> u16 {
        self.regs[(at & 0x7FFF) as usize / 2]
    }

    pub fn set(&mut self, at: u32, value: u16) {
        self.regs[(at & 0x7FFF) as usize / 2] = value;
    }

    /// Television of 50 fields a second, as the game set it.
    pub fn fifty(&self) -> bool {
        self.get(VI + 2) >> 8 & 3 == 1
    }

    /// The picture comes at twice the speed, so that each field is all of it: 480p.
    fn progressive(&self) -> bool {
        self.get(VI + 0x6C) & 1 != 0
    }

    /// The lines of a field, the longer one if there are two.
    fn lines_of_field(&self) -> u32 {
        let lines = self.lines();
        if self.progressive() {
            lines
        } else {
            lines.div_ceil(2)
        }
    }

    /// The lines of a whole picture.
    fn lines(&self) -> u32 {
        if self.fifty() {
            625
        } else {
            525
        }
    }

    pub fn is_japanese(&self) -> bool {
        self.get(0x206E) & 2 != 0
    }

    pub fn cycles_per_line(&self) -> u64 {
        let dots = if self.fifty() { 864 } else { 858 };
        (self.model.cycles_per_dot() * dots) >> u32::from(self.progressive())
    }

    pub fn get32(&self, at: u32) -> u32 {
        u32::from(self.get(at)) << 16 | u32::from(self.get(at + 2))
    }

    pub fn set32(&mut self, at: u32, value: u32) {
        self.set(at, (value >> 16) as u16);
        self.set(at + 2, value as u16);
    }
}

impl Console {
    /// Interrupts that wait, and are let through.
    pub fn interrupts(&self) -> u32 {
        self.causes() & self.hw.get32(PI + 4)
    }

    fn causes(&self) -> u32 {
        let hw = &self.hw;
        let mut causes = 1 << 16;
        let mut add = |yes: bool, cause: u32| {
            if yes {
                causes |= cause;
            }
        };
        let di = hw.get32(DI);
        add(di & di << 1 & 0x54 != 0 || self.cover_calls(), cause::DISC);
        let si = hw.get32(SI + 0x34);
        let new = si & 0x0800_0000 != 0 && hw.get32(SI + 0x38) & ALL_NEW != 0;
        add(si & si << 1 & 0x8000_0000 != 0 || new, cause::SERIAL);
        add(self.exi.interrupt(), cause::EXPANSION);
        let ai = hw.get32(AI);
        add(ai & 0x0C == 0x0C, cause::AUDIO);
        let dsp = hw.get(DSP + 0x0A);
        // Each flag has its mask one bit above.
        add([3, 5, 7].iter().any(|&bit| dsp >> bit & 3 == 3), cause::DSP);
        let video = (0..4).any(|i| hw.get(VI + 0x30 + i * 4) & 0x9000 == 0x9000);
        add(video, cause::VIDEO);
        let pe = hw.get(PE + 0x0A);
        add(pe & 5 == 5, cause::TOKEN);
        add(pe & 10 == 10, cause::FINISH);
        add(self.gx.interrupt(hw), cause::COMMANDS);
        add(self.wii.as_ref().is_some_and(|wii| wii.calls()), cause::WII);
        causes
    }

    pub fn register_read(&mut self, at: u32) -> u16 {
        let at = at & 0x7FFE;
        match at {
            0x2C02 => 1,
            // The beam's place.
            0x202C => self.hw.line as u16,
            0x202E => {
                let line = self.hw.cycles_per_line();
                let gone = line - self.until(Event::Line).min(line);
                (gone / self.hw.model.cycles_per_dot() + 1) as u16
            }
            _ if (0x5000..0x5040).contains(&at) => self.dsp_read(at),
            // Whether a mark or the finished picture calls is not seen here: a game writes back
            // what it reads and its own flag, which would take away the other call as well.
            0x100A => self.hw.get(at) & 3,
            // The graphics processor is quick: what was sent before is read by now. Some games
            // note the places in the ring right after sending.
            _ if at < 0x80 => {
                self.run_commands();
                self.gx.cp_read(at, &self.hw)
            }
            _ if (PI..PI + 0x40).contains(&at) || (EXI..EXI + 0x40).contains(&at) => {
                let word = self.register_read32(at & !3);
                if at & 2 == 0 {
                    (word >> 16) as u16
                } else {
                    word as u16
                }
            }
            _ => self.hw.get(at),
        }
    }

    pub fn register_read32(&mut self, at: u32) -> u32 {
        let at = at & 0x7FFC;
        match at {
            0x3000 => self.causes(),
            0x302C => 0x2465_00B1,
            _ if (EXI..EXI + 0x40).contains(&at) => self.exi.read(at),
            // Three words for each controller: what is sent to it, and its answer.
            _ if (SI..SI + 0x30).contains(&at) && !(at - SI).is_multiple_of(12) => {
                let (number, word) = ((at - SI) / 12, (at - SI) % 12 / 4 - 1);
                let status = self.hw.get32(SI + 0x38);
                let read = PAD_NEW >> (8 * number);
                self.hw.set32(SI + 0x38, status & !read);
                self.pad_words(number as usize)
                    .map_or(NO_ANSWER, |words| words[word as usize])
            }
            0x6434 => {
                let new = self.hw.get32(SI + 0x38) & ALL_NEW != 0;
                self.hw.get32(at) | u32::from(new) << 28
            }
            0x6C08 => self.stream_count(),
            _ if (PI..PI + 0x40).contains(&at) => self.hw.get32(at),
            _ => u32::from(self.register_read(at)) << 16 | u32::from(self.register_read(at + 2)),
        }
    }

    pub fn register_write(&mut self, at: u32, value: u16) {
        let at = at & 0x7FFE;
        match at {
            _ if at < 0x80 => {
                self.gx.cp_write(at, value, &mut self.hw);
                self.run_commands();
            }
            0x100A => {
                // Writing a one takes the flag away.
                let flags = self.hw.get(at) & 0x0C & !value;
                self.hw.set(at, value & 3 | flags);
                self.look_for_interrupts();
            }
            // Which country the console is from cannot be written.
            0x206E => {}
            _ if (0x5000..0x5040).contains(&at) => self.dsp_write(at, value),
            _ => {
                self.hw.set(at, value);
                if (0x2030..0x2040).contains(&at) {
                    self.look_for_interrupts();
                }
            }
        }
    }

    pub fn register_write32(&mut self, at: u32, value: u32) {
        let at = at & 0x7FFC;
        match at {
            0x3000 => {}
            0x3004 => {
                self.hw.set32(at, value);
                self.look_for_interrupts();
            }
            DI => {
                let flags = self.hw.get32(DI) & 0x54 & !value;
                self.hw.set32(DI, value & 0x2A | flags);
                self.look_for_interrupts();
            }
            COVER => self.write_cover(value),
            0x601C => {
                self.hw.set32(at, value);
                if value & 1 != 0 {
                    self.start_disc_command();
                }
            }
            _ if (EXI..EXI + 0x40).contains(&at) => self.exi_write(at, value),
            0x6434 => {
                let flags = self.hw.get32(at) & 0x8000_0000 & !value;
                self.hw.set32(at, value & 0x6FFF_FFFE | flags);
                if value & 1 != 0 {
                    self.serial_transfer(value);
                }
                self.look_for_interrupts();
            }
            // A one takes a mistake of the transfers away.
            0x6438 => {
                let left = self.hw.get32(at) & !(value & 0x0F0F_0F0F);
                self.hw.set32(at, left);
            }
            AI => self.write_stream_control(value),
            0x6C04 => {
                self.play_stream();
                self.hw.set32(at, value);
            }
            0x6C08 => {}
            0x6C0C => {
                self.hw.set32(at, value);
                self.await_count();
            }
            _ => {
                self.register_write(at, (value >> 16) as u16);
                self.register_write(at + 2, value as u16);
            }
        }
    }

    /// The next line of the picture begins.
    pub fn next_line(&mut self) {
        let lines = self.hw.lines();
        self.hw.line = self.hw.line % lines + 1;
        for i in 0..4 {
            let at = VI + 0x30 + i * 4;
            let wanted = u32::from(self.hw.get(at)) & 0x7FF;
            if wanted == self.hw.line {
                self.hw.set(at, self.hw.get(at) | 0x8000);
            }
        }
        let is_second = !self.hw.progressive() && self.hw.line == lines.div_ceil(2);
        if self.hw.line == 1 || is_second {
            self.fields += 1;
            self.play_stream();
        }
        self.ask_pads();
        self.look_for_interrupts();
    }

    /// The console asks the controllers by itself, so many times a field and with so many
    /// lines between; some games want to be called each time.
    fn ask_pads(&mut self) {
        let how = self.hw.get32(SI + 0x30);
        let (lines, times) = ((how >> 16 & 0x3FF).max(1), (how >> 8 & 0xFF).max(1));
        let line = (self.hw.line - 1) % self.hw.lines_of_field();
        if line.is_multiple_of(lines) && line / lines < times {
            let mut status = self.hw.get32(SI + 0x38);
            for (i, pad) in self.hw.pads.iter().enumerate() {
                let asked = how >> (7 - i) & 1 != 0;
                if asked {
                    let bit = if pad.plugged { PAD_NEW } else { PAD_SILENT };
                    status |= bit >> (8 * i);
                }
            }
            self.hw.set32(SI + 0x38, status);
        }
    }

    /// Whether a game wants a controller to shake.
    pub fn shakes(&self, number: usize) -> bool {
        let sent = self.hw.get32(SI + 12 * (number as u32 & 3));
        sent >> 16 & 0xFF == 0x40 && sent & 3 == 1
    }

    fn pad_words(&self, number: usize) -> Option<[u32; 2]> {
        let pad = self.hw.pads.get(number).filter(|pad| pad.plugged)?;
        Some([
            u32::from(pad.buttons | 0x80) << 16
                | u32::from(pad.stick[0]) << 8
                | u32::from(pad.stick[1]),
            u32::from_be_bytes([
                pad.c_stick[0],
                pad.c_stick[1],
                pad.triggers[0],
                pad.triggers[1],
            ]),
        ])
    }

    /// Asks a controller directly.
    fn serial_transfer(&mut self, control: u32) {
        let buffer = SI + 0x80;
        let command = self.hw.get(buffer) >> 8;
        let number = control >> 1 & 3;
        let mut error = 0;
        if let Some(pad) = self.pad_words(number as usize) {
            match command {
                0x00 | 0xFF => self.hw.set32(buffer, 0x0900_0000),
                0x40..=0x42 => {
                    self.hw.set32(buffer, pad[0]);
                    self.hw.set32(buffer + 4, pad[1]);
                    self.hw.set32(buffer + 8, 0);
                }
                _ => self.note(|| format!("controller command {command:02X}")),
            }
        } else {
            let status = self.hw.get32(SI + 0x38);
            self.hw
                .set32(SI + 0x38, status | PAD_SILENT >> (8 * number));
            error = 0x2000_0000;
        }
        let at = SI + 0x34;
        let kept = self.hw.get32(at) & !0x2000_0001;
        self.hw.set32(at, kept | error | 0x8000_0000);
    }

    fn start_disc_command(&mut self) {
        let command = self.hw.get32(DI + 8);
        let bytes = self.hw.get32(DI + 0x18);
        let hz = self.hw.model.hz();
        let delay = match command >> 24 {
            0xA8 => u64::from(bytes) * hz / DISC_SPEED + hz / 2000,
            _ => hz / 5000,
        };
        self.schedule(Event::Disc, delay);
    }

    pub fn disc_done(&mut self) {
        let command = self.hw.get32(DI + 8);
        let at = u64::from(self.hw.get32(DI + 12)) << 2;
        let (to, bytes) = (self.hw.get32(DI + 0x14), self.hw.get32(DI + 0x18));
        let refused = self.is_open() && command >> 24 != 0xE0;
        match command >> 24 {
            _ if refused => {}
            0xA8 => {
                let mut data = vec![0; bytes as usize & 0x1FF_FFFF];
                let read = match &mut self.disc {
                    Some(disc) => disc.read(at, &mut data).map_err(|e| e.to_string()),
                    None => Err("no disc".into()),
                };
                if let Err(error) = read {
                    self.note(|| format!("disc: {error}"));
                }
                if let Some(block) = self.ram_block(to, data.len()) {
                    block.copy_from_slice(&data);
                }
                self.forget_code(to, bytes);
            }
            0x12 => {
                if let Some(block) = self.ram_block(to, 32) {
                    block.fill(0);
                    block[4..8].copy_from_slice(&0x2001_0608u32.to_be_bytes());
                    block[8] = 0x61;
                }
            }
            0xE1 => self.stream_command(command, at as u32, self.hw.get32(DI + 16)),
            0xE2 => {
                let answer = self.stream_answer(command);
                self.hw.set32(DI + 0x20, answer);
            }
            0xE0 => {
                let trouble = if self.is_open() { OPEN_ERROR } else { 0 };
                self.hw.set32(DI + 0x20, trouble);
            }
            0xAB | 0xE3 | 0xE4 => self.hw.set32(DI + 0x20, 0),
            other => self.note(|| format!("drive command {other:02X}")),
        }
        self.hw.set32(DI + 0x18, 0);
        self.hw.set32(DI + 0x1C, self.hw.get32(DI + 0x1C) & !1);
        self.hw
            .set32(DI, self.hw.get32(DI) | if refused { 4 } else { 0x10 });
        self.look_for_interrupts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn europe_has_fifty_fields_a_second() {
        let mut hw = Hw::default();
        let picture = |hw: &Hw| u64::from(hw.lines()) * hw.cycles_per_line();
        // 30 pictures of two fields take a thousandth longer than a second.
        assert_eq!(picture(&hw) * 30_000, hw.model.hz() * 1001);
        hw.set(VI + 2, 0x101);
        assert_eq!(picture(&hw) * 25, hw.model.hz());
    }

    #[test]
    fn a_whole_picture_in_each_field_takes_as_long() {
        for model in [Model::GameCube, Model::Wii] {
            let mut console = Console::of(model);
            let mut lines_of = |fields: u64| {
                let end = console.fields + fields;
                let lines = (1..).take_while(|_| {
                    console.next_line();
                    console.fields != end
                });
                (lines.count() as u64 + 1) * console.hw.cycles_per_line()
            };
            let two_fields = lines_of(2);
            console.hw.set(VI + 0x6C, 1);
            let mut fields = 0;
            let start = console.fields;
            while console.fields != start + 2 {
                console.next_line();
                fields += console.hw.cycles_per_line();
            }
            assert_eq!(fields, two_fields);
        }
    }
}
