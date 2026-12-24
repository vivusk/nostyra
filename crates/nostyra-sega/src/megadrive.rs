//! The Mega Drive.

mod boards;
mod bus;
mod clock;
mod eeprom;
mod memory;
mod pads;
mod sound;
#[cfg(test)]
mod tests;

use nostyra_core_kit::{StateCodec, StateItem, MAX_PORTS};

use crate::dc_filter::DcFilter;
use crate::m68k::M68k;
use crate::step_buffer::StepBuffer;
use crate::svp::Svp;
use crate::vdp::{Vdp, LINE, LONGEST_COPY};
use bus::Bus;
use memory::Memory16;
pub use memory::MAX_BATTERY;
use pads::Players;
pub use pads::Plugged;
use sound::{Sound, Z80_CYCLE};

const CLOCK_NTSC: f64 = 53_693_175.0;
const CLOCK_PAL: f64 = 53_203_424.0;
/// Longer than any frame can be: one whose picture ends within the longest copy.
const LONGEST_FRAME: i32 = LONGEST_COPY + 2 * 313 * LINE;
/// How far the 68000 runs ahead of a Z80 that uses the same memory.
const SHARED_STEP: i32 = LINE / 8;
/// Master clocks per sample of the FM chip.
const SAMPLE: f64 = 1008.0;

pub struct MegaDrive {
    pub pal: bool,
    /// Whether the cartridge says that it knows the controller with six buttons.
    pub six_buttons: bool,
    cpu: M68k,
    bus: Bus,
    audio: Vec<i16>,
    /// Sound of the noise chip, waiting to be mixed.
    beeps: Vec<[i32; 2]>,
    filter: DcFilter,
    /// Whether a frame has been played.
    running: bool,
}

impl MegaDrive {
    pub fn new(file: &[u8]) -> Option<Self> {
        let rom = if is_interleaved(file) {
            deinterleave(file)
        } else {
            file.to_vec()
        };
        if rom.len() < 0x200 {
            return None;
        }
        let region = Region::of_cartridge(&rom);
        let pal = region == Region::Europe;
        let version = match region {
            Region::Japan => 0x20,
            Region::America => 0xA0,
            Region::Europe => 0xE0,
        };
        let sample_rate = Self::clock_rate(pal) / SAMPLE;
        let steps = StepBuffer::new(
            sample_rate,
            Self::clock_rate(pal) / f64::from(Z80_CYCLE),
            LONGEST_FRAME / Z80_CYCLE,
        );
        let mut console = Self {
            pal,
            six_buttons: rom[0x190..0x1A0].contains(&b'6'),
            cpu: M68k::default(),
            bus: Bus::new(
                Memory16::new(&rom),
                Vdp::new(pal),
                Sound::new(steps),
                Svp::of_cartridge(&rom),
                version,
            ),
            audio: Vec::with_capacity(4096),
            beeps: Vec::with_capacity(2048),
            filter: DcFilter::default(),
            running: false,
        };
        console.cpu.reset(&mut console.bus);
        Some(console)
    }

    fn clock_rate(pal: bool) -> f64 {
        if pal {
            CLOCK_PAL
        } else {
            CLOCK_NTSC
        }
    }

    pub fn sample_rate(&self) -> f64 {
        Self::clock_rate(self.pal) / SAMPLE
    }

    pub fn fps(&self) -> f64 {
        let lines = if self.pal { 313.0 } else { 262.0 };
        Self::clock_rate(self.pal) / (lines * f64::from(LINE))
    }

    /// The reset button.
    pub fn reset(&mut self) {
        self.bus.memory.reset();
        self.bus.sound.reset();
        if let Some(svp) = &mut self.bus.svp {
            svp.reset();
        }
        for port in &mut self.bus.ports {
            port.reset();
        }
        self.cpu.reset(&mut self.bus);
    }

    /// Runs from the end of one picture to the end of the next.
    pub fn run_frame(
        &mut self,
        pads: &[u16; MAX_PORTS],
        plugged: [Plugged; 2],
        video: bool,
        audio: bool,
    ) {
        self.running = true;
        let bus = &mut self.bus;
        bus.players = Players::new(pads);
        for (port, plugged) in bus.ports.iter_mut().zip(plugged) {
            port.plugged = plugged;
        }
        bus.vdp.drawing = video;
        bus.sound.chips().listening = audio;
        bus.vdp.catch_up(0);
        let end = loop {
            let now = bus.clock.now(self.cpu.time.clock);
            if let Some(end) = bus.vdp.catch_up_within_picture(now) {
                break end;
            }
            if now >= LONGEST_FRAME {
                break now;
            }
            let mut event = bus.vdp.next_event();
            if bus.sound.shares_work_ram() {
                bus.sound.catch_up(&mut bus.memory, now);
                event = event.min(now + SHARED_STEP);
            }
            let event = bus.clock.processor(event);
            // At least one instruction, so that every frame comes to an end.
            self.cpu.run(bus, event.max(self.cpu.time.clock + 1));
        };
        bus.sound.end_frame(&mut bus.memory, end);
        bus.vdp.rebase(end);
        if let Some(svp) = &mut bus.svp {
            svp.rebase(end);
        }
        let clock = bus.clock.rebase(self.cpu.time.clock, end);
        self.cpu.rebase(self.cpu.time.clock - clock);
        for port in &mut bus.ports {
            port.rebase(end);
        }
        if audio {
            self.mix(end);
        }
    }

    fn mix(&mut self, clocks: i32) {
        let chips = self.bus.sound.chips();
        let beeps = &mut self.beeps;
        chips
            .steps
            .finish(clocks / Z80_CYCLE, |_, level| beeps.push(level));
        let tones = &mut chips.ym.samples;
        let count = tones.len().min(beeps.len());
        for (tone, beep) in tones.drain(..count).zip(beeps.drain(..count)) {
            let level = [tone[0] + beep[0], tone[1] + beep[1]];
            self.audio.extend(self.filter.filter(level));
        }
    }

    pub fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    /// Pixels, width and height; lines are [`vdp::WIDTH`] apart.
    pub fn picture(&self) -> (&[u32], usize, usize) {
        let vdp = &self.bus.vdp;
        (vdp.pixels(), vdp.width(), vdp.height())
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        self.bus.memory.battery_ram(self.running)
    }

    pub fn battery_ram_size(&self) -> usize {
        self.bus.memory.battery_ram_size()
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        self.bus.memory.work_ram()
    }

    #[cfg(test)]
    pub fn forget_sound(&mut self) {
        self.bus.sound.chips().ym.forget_sound();
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let bus = &mut self.bus;
        bus.memory.sync(codec, battery_ram);
        codec.field("cpu", &mut self.cpu);
        self.cpu.limit();
        StateItem::sync(&mut bus.clock, codec);
        let clock = self.cpu.time.clock.clamp(0, LONGEST_COPY);
        self.cpu.time.clock = clock;
        bus.clock.limit(clock);
        let now = bus.clock.now(clock);
        bus.vdp.sync(codec, now);
        bus.sound.sync(codec, now);
        if let Some(svp) = &mut bus.svp {
            svp.sync(codec, now);
        }
        for port in &mut bus.ports {
            StateItem::sync(port, codec);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Japan,
    America,
    Europe,
}

impl Region {
    /// The header lists where the game may run, as letters or as one digit of bits.
    fn of_cartridge(rom: &[u8]) -> Self {
        let codes = &rom[0x1F0..0x1F3];
        if codes == b"EUR" {
            return Self::Europe;
        }
        let digit = char::from(codes[0])
            .to_digit(16)
            .filter(|_| codes[0] != b'E');
        let has = |letter: u8, bit: u32| match digit {
            Some(bits) => bits & bit != 0,
            None => codes.contains(&letter),
        };
        if has(b'U', 4) {
            Self::America
        } else if has(b'J', 1) {
            Self::Japan
        } else if has(b'E', 8) {
            Self::Europe
        } else {
            Self::America
        }
    }
}

/// What copiers of old put in front of a file.
const COPIER_HEADER: usize = 0x200;

/// Whether a copier has stored the file. Its name does not tell: there are plain files named
/// `smd` and the other way round. Genesis Plus GX runs both, too.
fn is_interleaved(file: &[u8]) -> bool {
    file.len() % 0x400 == COPIER_HEADER && file.get(0x100..0x104) != Some(b"SEGA")
}

/// Copiers stored 16 KiB at a time with the odd bytes first, after a header.
fn deinterleave(file: &[u8]) -> Vec<u8> {
    let mut rom = Vec::with_capacity(file.len());
    for block in file[COPIER_HEADER..].as_chunks::<0x4000>().0 {
        let (odd, even) = block.split_at(0x2000);
        rom.extend(even.iter().zip(odd).flat_map(|(even, odd)| [*even, *odd]));
    }
    rom
}
