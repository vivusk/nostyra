//! SG-1000, Master System and Game Gear.

mod bus;

use bus::Bus8;
use nostyra_core_kit::{StateCodec, MAX_PORTS};

use crate::cartridge8::Memory8;
use crate::dc_filter::DcFilter;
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

/// Where in its first line the processor starts, for the same reason as
/// [`FIRST_LINE`](crate::vdp::FIRST_LINE).
const FIRST_CLOCK: i32 = 77;
/// From the start of a line to the interrupts that come with it.
const IRQ_DELAY: i32 = 12;

pub struct Console8 {
    pub system: System,
    pub pal: bool,
    cpu: Z80,
    bus: Bus8,
    audio: Vec<i16>,
    filter: DcFilter,
    /// Whether a frame has been played.
    running: bool,
}

impl Console8 {
    pub fn new(system: System, file: &[u8]) -> Option<Self> {
        if file.is_empty() {
            return None;
        }
        let noise = if system == System::Sg1000 {
            NoiseKind::Discrete
        } else {
            NoiseKind::Sega
        };
        let memory = Memory8::new(system, file);
        let pal = memory.made_for_pal();
        let clock = if pal { CLOCK_PAL } else { CLOCK_NTSC };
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
            filter: DcFilter::default(),
            running: false,
        };
        console.reset();
        console.cpu.clock = FIRST_CLOCK;
        Some(console)
    }

    pub fn reset(&mut self) {
        self.cpu.reset();
        if self.system != System::Sg1000 {
            // Where the console's start-up program leaves the stack.
            self.cpu.sp = 0xDFF0;
        }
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
        self.bus.drawing = video;
        self.bus.set_pads(pads, master_tap);
        let longest = LINE * 2 * i32::from(self.bus.video.lines_per_frame());
        let mut raised = self.bus.video.irq();
        loop {
            self.bus.video.start_line(video);
            let start = self.bus.line_start;
            let pause = self.bus.take_pause();
            if pause || self.bus.video.irq() && !raised {
                self.bus.hold_irq(!raised);
                self.cpu.run(&mut self.bus, start + IRQ_DELAY);
                self.bus.hold_irq(false);
                if pause {
                    self.cpu.nmi(&mut self.bus);
                }
            }
            self.bus.plan();
            while self.cpu.clock < self.bus.next_event {
                let end = self.bus.next_event;
                self.cpu.run(&mut self.bus, end);
                self.bus.plan();
            }
            self.bus.catch_up_video(i32::MAX);
            raised = self.bus.video.irq();
            self.bus.end_line();
            if self.bus.video.takes_picture() || self.bus.line_start >= longest {
                break;
            }
        }
        let end = self.bus.line_start;
        self.bus.catch_up_sound(end);
        self.cpu.rebase(end);
        self.bus.rebase_sound(end);
        self.bus.line_start = 0;
        if audio {
            let (audio, filter) = (&mut self.audio, &mut self.filter);
            self.bus
                .steps
                .finish(end, |_, level| audio.extend(filter.filter(level)));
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

    #[cfg(test)]
    pub fn forget_sound(&mut self) {
        self.bus.forget_sound();
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        self.bus.memory.sync(codec, battery_ram);
        codec.field("cpu", &mut self.cpu);
        self.bus.sync(codec, self.cpu.clock);
        self.cpu.clock = self.cpu.clock.clamp(0, LINE);
        self.cpu.mode = self.cpu.mode.min(2);
    }
}
