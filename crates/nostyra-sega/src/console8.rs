//! SG-1000, Master System and Game Gear.

mod bus;

use bus::Bus8;
use nostyra_core_kit::{StateCodec, MAX_PORTS};

use crate::cartridge8::Memory8;
use crate::psg::{NoiseKind, Psg};
use crate::step_buffer::StepBuffer;
use crate::system::System;
use crate::video8::{Video8, WIDTH};
use crate::z80::Z80;

/// Processor cycles per line.
const LINE: i32 = 228;
pub const CLOCK_NTSC: f64 = 3_579_545.0;
pub const CLOCK_PAL: f64 = 3_546_893.0;
pub const SAMPLE_RATE: f64 = 48_000.0;

pub struct Console8 {
    pub system: System,
    pub pal: bool,
    cpu: Z80,
    bus: Bus8,
    audio: Vec<i16>,
    /// Slowly follows the middle of the sound, which is then taken away.
    middle: [i32; 2],
    /// Whether a frame has been played.
    running: bool,
}

impl Console8 {
    pub fn new(system: System, file: &[u8]) -> Option<Self> {
        if file.is_empty() {
            return None;
        }
        let pal = false;
        let noise = if system == System::Sg1000 {
            NoiseKind::Discrete
        } else {
            NoiseKind::Sega
        };
        let clock = if pal { CLOCK_PAL } else { CLOCK_NTSC };
        let memory = Memory8::new(system, file);
        let video = Video8::new(system, pal);
        // A frame may last two when the program changes the height of the picture.
        let longest = LINE * 2 * i32::from(video.lines_per_frame() + 1);
        let mut console = Self {
            system,
            pal,
            cpu: Z80::new(),
            bus: Bus8::new(
                memory,
                video,
                Psg::new(noise),
                StepBuffer::new(SAMPLE_RATE, clock, longest),
            ),
            audio: Vec::with_capacity(4096),
            middle: [0; 2],
            running: false,
        };
        console.reset();
        Some(console)
    }

    pub fn reset(&mut self) {
        self.cpu.reset();
        // Where the console's start-up program leaves the stack.
        self.cpu.sp = 0xDFF0;
        self.bus.reset();
    }

    pub fn fps(&self) -> f64 {
        let clock = if self.pal { CLOCK_PAL } else { CLOCK_NTSC };
        clock / (f64::from(LINE) * f64::from(self.bus.video.lines_per_frame()))
    }

    /// Runs from the end of one picture to the end of the next.
    pub fn run_frame(
        &mut self,
        pads: &[u16; MAX_PORTS],
        master_tap: bool,
        video: bool,
        audio: bool,
    ) {
        self.running = true;
        self.bus.listening = audio;
        self.bus.set_pads(pads, master_tap);
        if self.bus.take_pause() {
            self.cpu.nmi(&mut self.bus);
        }
        let mut end = 0;
        for _ in 0..2 * self.bus.video.lines_per_frame() {
            self.bus.video.start_line(video);
            self.bus.line_start = end;
            end += LINE;
            self.cpu.run(&mut self.bus, end);
            self.bus.video.end_line();
            if usize::from(self.bus.video.line) == self.bus.video.height() {
                break;
            }
        }
        self.bus.catch_up_sound(end);
        self.cpu.rebase(end);
        self.bus.psg.rebase(end);
        self.bus.line_start = 0;
        if audio {
            let (audio, middle) = (&mut self.audio, &mut self.middle);
            self.bus.steps.finish(end, |_, level| {
                for (middle, level) in middle.iter_mut().zip(level) {
                    *middle += ((level << 10) - *middle) >> 10;
                    let sample = level - (*middle >> 10);
                    audio.push(sample.clamp(-0x8000, 0x7FFF) as i16);
                }
            });
        }
    }

    pub fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    /// Pixels, width and height; lines are [`WIDTH`] apart.
    pub fn picture(&self) -> (&[u32], usize, usize) {
        let rows = self.bus.video.visible_rows();
        let (left, width) = if self.system == System::GameGear {
            (48, 160)
        } else {
            (0, WIDTH)
        };
        let pixels = &self.bus.video.pixels()[rows.start * WIDTH + left..];
        (pixels, width, rows.len())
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

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        self.bus.memory.sync(codec, battery_ram);
        codec.field("cpu", &mut self.cpu);
        self.bus.sync(codec, self.cpu.clock);
        self.cpu.clock = self.cpu.clock.clamp(0, LINE);
        self.cpu.mode = self.cpu.mode.min(2);
    }
}
