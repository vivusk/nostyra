//! The whole machine and its event-driven scheduler.
//!
//! The CPU runs undisturbed until the next event of the scanline (IRQ, DRAM refresh,
//! HBlank, line end). Everything else (sound, picture) is brought up to date at events
//! or when the CPU looks at it, never cycle by cycle.

use crate::apu::Apu;
use crate::cartridge::Cartridge;
use crate::chips::Chip;
use crate::cpu_io::CpuIo;
use crate::dma::DmaChannel;
use crate::memory_map::MemoryMap;
use crate::ppu::Ppu;
use crate::processor::Processor;

/// Master clocks per scanline.
pub(crate) const LINE_CLOCKS: i32 = 1364;
const REFRESH_AT: i32 = 538;
const REFRESH_CLOCKS: i32 = 40;
/// HBlank: the visible part of the line is over, HDMA runs.
const HBLANK_AT: i32 = 1104;
/// Scanlines between sound catch-ups: bounds how late a sample upload can be heard.
const APU_SYNC_LINES: u16 = 16;

const NMI_NATIVE: u16 = 0xFFEA;
const NMI_EMULATION: u16 = 0xFFFA;
const IRQ_NATIVE: u16 = 0xFFEE;
const IRQ_EMULATION: u16 = 0xFFFE;

/// Fixed events of a scanline, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum LineEvent {
    Refresh,
    HBlank,
    LineEnd,
}

impl LineEvent {
    pub(crate) fn at(self) -> i32 {
        match self {
            Self::Refresh => REFRESH_AT,
            Self::HBlank => HBLANK_AT,
            Self::LineEnd => LINE_CLOCKS,
        }
    }
}

/// The main CPU with the whole console around it. Its clock counts master clocks since the
/// start of the current scanline.
pub type Console = Processor<SnesBus>;

/// Everything but the main CPU.
pub struct SnesBus {
    pub(crate) io: CpuIo,
    pub(crate) dma: [DmaChannel; 8],
    pub(crate) ppu: Ppu,
    pub(crate) apu: Apu,
    pub(crate) chip: Chip,
    /// `clock` up to which the chip has run, and whether it pulls the IRQ line.
    pub(crate) chip_clock: i32,
    /// Time of the last scanline event, which the chip may not have reached yet.
    pub(crate) chip_due: i32,
    pub(crate) chip_irq: bool,
    pub(crate) line_event: LineEvent,
    /// `clock` up to which the sound unit has been told about time.
    pub(crate) apu_clock: i32,
    pub(crate) line: u16,
    pub(crate) lines_per_frame: u16,
    pub(crate) frame_done: bool,
    pub(crate) pal: bool,
    pub(crate) fast_rom: bool,
}

impl Console {
    pub fn new(cart: &Cartridge) -> Self {
        let bus = SnesBus {
            io: CpuIo::default(),
            dma: Default::default(),
            ppu: Ppu::new(cart.pal),
            apu: Apu::new(),
            chip: Chip::default(),
            chip_clock: 0,
            chip_due: 0,
            chip_irq: false,
            line_event: LineEvent::Refresh,
            apu_clock: 0,
            line: 0,
            lines_per_frame: if cart.pal { 312 } else { 262 },
            frame_done: false,
            pal: cart.pal,
            fast_rom: false,
        };
        let mut console = Self::with_bus(MemoryMap::new(cart), bus);
        console.map.wram_mut().fill(0x55);
        console.map.sram_mut().fill(0x60);
        console.install_chip(cart);
        console.reset();
        console
    }

    /// The console's reset button: memory survives, the chips restart.
    pub fn reset(&mut self) {
        self.reset_registers();
        self.bus.io = CpuIo::default();
        self.bus.dma = Default::default();
        self.set_fast_rom(false);
        self.bus.ppu.reset();
        self.bus.apu.reset();
        self.reset_chip();
        (self.clock, self.bus.apu_clock, self.bus.line) = (0, 0, 0);
        self.bus.line_event = LineEvent::Refresh;
        self.cpu.pc = self.read16_bank0(0xFFFC);
        self.plan_next_event();
    }

    /// Runs to the start of the next vertical blank. `pads` are the controller states
    /// in hardware bit order (B in bit 15).
    pub fn run_frame(&mut self, pads: [u16; 2], render: bool) {
        self.bus.io.pads = pads;
        self.bus.ppu.render = render;
        self.bus.frame_done = false;
        while !self.bus.frame_done {
            self.run_events();
            self.enter_pending_interrupt();
            self.plan_next_event();
            if self.bus.io.nmi_pending {
                self.next_event = self.clock + 1; // one instruction, then the NMI
            }
            if self.waiting || self.stopped {
                self.clock = self.clock.max(self.next_event);
                continue;
            }
            self.run_to_event();
        }
        self.sync_apu();
        self.sync_due_chip();
    }

    pub(crate) fn set_fast_rom(&mut self, fast: bool) {
        if self.bus.fast_rom != fast {
            self.bus.fast_rom = fast;
            self.map.set_fast_rom(fast);
        }
    }

    pub(crate) fn plan_next_event(&mut self) {
        self.next_event = self.bus.line_event.at();
        if let Some(at) = self.bus.io.irq_position(self.bus.line) {
            self.next_event = self.next_event.min(at);
        }
    }

    /// Handles every event the clock has passed. Also called from inside long DMAs.
    pub(crate) fn run_events(&mut self) {
        loop {
            if let Some(at) = self.bus.io.irq_position(self.bus.line) {
                if self.clock >= at && at <= self.bus.line_event.at() {
                    self.bus.io.raise_irq();
                    self.idle.dirty = true;
                }
            }
            if self.clock < self.bus.line_event.at() {
                return;
            }
            self.sync_chip_at_event();
            match self.bus.line_event {
                LineEvent::Refresh => {
                    self.clock += REFRESH_CLOCKS;
                    self.idle.shift_clock(REFRESH_CLOCKS);
                    self.bus.line_event = LineEvent::HBlank;
                }
                LineEvent::HBlank => {
                    self.bus.line_event = LineEvent::LineEnd;
                    if self.bus.line <= self.bus.ppu.visible_lines() {
                        if self.bus.line > 0 {
                            self.bus.ppu.draw_line(self.bus.line);
                        }
                        self.run_hdma();
                    }
                }
                LineEvent::LineEnd => {
                    self.bus.line_event = LineEvent::Refresh;
                    self.clock -= LINE_CLOCKS;
                    self.idle.shift_clock(-LINE_CLOCKS);
                    self.bus.apu_clock -= LINE_CLOCKS;
                    self.bus.chip_clock -= LINE_CLOCKS;
                    self.bus.chip_due -= LINE_CLOCKS;
                    self.start_line();
                }
            }
        }
    }

    fn start_line(&mut self) {
        self.bus.line += 1;
        self.bus.io.irq_done_on_line = false;
        if self.bus.line == self.bus.lines_per_frame {
            self.bus.line = 0;
            self.idle.dirty = true;
            self.bus.io.leave_vblank();
            self.bus.ppu.start_frame();
            self.start_hdma();
        }
        if self.bus.line == self.bus.ppu.visible_lines() + 1 {
            self.idle.dirty = true;
            self.bus.io.enter_vblank();
            self.bus.ppu.enter_vblank();
            self.bus.frame_done = true;
        }
        self.bus.ppu.line = self.bus.line;
        if self.bus.line.is_multiple_of(APU_SYNC_LINES) {
            self.sync_apu();
        }
    }

    pub(crate) fn enter_pending_interrupt(&mut self) {
        if self.stopped {
            return;
        }
        let (native, emulation) = if self.bus.io.nmi_pending {
            // The CPU finishes one more instruction first. FF6 polls $4210 with NMI on and
            // only ever sees the flag because of that.
            if std::mem::take(&mut self.bus.io.nmi_delayed) && !self.waiting {
                return;
            }
            self.bus.io.nmi_pending = false;
            (NMI_NATIVE, NMI_EMULATION)
        } else if self.bus.io.irq_flag || self.bus.chip_irq {
            // WAI wakes up on a masked IRQ too, without taking it.
            self.waiting = false;
            if self.cpu.irq_off {
                return;
            }
            (IRQ_NATIVE, IRQ_EMULATION)
        } else {
            return;
        };
        self.interrupt(native, emulation);
    }

    /// Runs the sound unit up to the CPU's current time.
    pub(crate) fn sync_apu(&mut self) {
        let elapsed = self.clock - self.bus.apu_clock;
        if elapsed > 0 {
            self.bus.apu_clock = self.clock;
            self.bus.apu.run_for(elapsed as u32, self.bus.pal);
        }
    }

    pub(crate) fn read_b_bus(&mut self, register: u8) -> u8 {
        self.idle.dirty = true;
        match register {
            0x40..=0x7F => {
                self.sync_apu();
                self.bus.apu.read_port(register & 3)
            }
            0x80 => self.bus.io.read_wram_port(&self.map.data[..]),
            _ => self.bus.ppu.read(register, self.clock),
        }
    }

    pub(crate) fn write_b_bus(&mut self, register: u8, value: u8) {
        match register {
            0x40..=0x7F => {
                self.sync_apu();
                self.bus.apu.write_port(register & 3, value);
            }
            0x80 => self.bus.io.write_wram_port(&mut self.map.data[..], value),
            0x81..=0x83 => self.bus.io.set_wram_address(register - 0x81, value),
            _ => self.bus.ppu.write(register, value),
        }
    }

    /// Whether to leave out the sound output. The program cannot tell the difference.
    pub fn set_muted(&mut self, muted: bool) {
        self.bus.apu.dsp.muted = muted;
    }

    /// Interleaved stereo samples made since the caller last cleared them.
    pub fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.bus.apu.dsp.output
    }

    pub fn is_pal(&self) -> bool {
        self.bus.pal
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        self.map.sram_mut()
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        self.map.wram_mut()
    }

    /// The finished picture: pixels (lines `ppu::MAX_WIDTH` apart), width and height.
    pub fn picture(&mut self) -> (&[u32], usize, usize) {
        let height = usize::from(self.bus.ppu.visible_lines());
        let width = self.bus.ppu.settle_width(height);
        (&self.bus.ppu.frame, width, height)
    }
}
