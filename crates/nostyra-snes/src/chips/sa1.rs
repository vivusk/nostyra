//! SA-1: a second 65816 at 10.74 MHz with its own RAM, DMA, maths unit and timer.
//!
//! The chip shares ROM and RAM with the console, so its processor borrows the console's
//! memory block whenever it runs. It is brought up to date at scanline events and when
//! the main CPU touches anything both sides can see.

use crate::cartridge::Cartridge;
use crate::chips::sa1_math::{Arithmetic, BitReader};
use crate::memory_map::MemoryMap;
use crate::processor::{Bus, Processor};
use crate::state_codec::{state_fields, StateCodec, StateItem};

/// Interrupt sources, as in CFR ($2301).
const FROM_SNES: u8 = 0x80;
const TIMER: u8 = 0x40;
pub const DMA_DONE: u8 = 0x20;
const NMI: u8 = 0x10;

const NMI_VECTOR: u16 = 0xFFEA;
const NMI_VECTOR_EMULATION: u16 = 0xFFFA;
const IRQ_VECTOR: u16 = 0xFFEE;
const IRQ_VECTOR_EMULATION: u16 = 0xFFFE;

/// Character conversion waiting for the SNES to fetch it, as in SFR ($2300).
pub const CONVERSION_READY: u8 = 0x20;

pub type Sa1 = Processor<Sa1Bus>;

#[derive(Default)]
pub struct Sa1Bus {
    /// CCNT: reset, wait, interrupts and message from the SNES.
    pub(super) control: u8,
    /// SCNT: vector switches and message to the SNES.
    pub(super) snes_control: u8,
    /// Interrupts raised towards the SNES, and those it lets through.
    pub(super) snes_flags: u8,
    pub(super) snes_enable: u8,
    /// Interrupts raised towards the SA-1, and those it lets through.
    pub(super) flags: u8,
    pub(super) enable: u8,
    pub(super) reset_vector: u16,
    pub(super) nmi_vector: u16,
    pub(super) irq_vector: u16,
    pub(super) snes_nmi_vector: u16,
    pub(super) snes_irq_vector: u16,
    pub(super) timer: Timer,
    /// CXB-FXB: which megabyte each quarter of the ROM area shows.
    pub(super) rom_banks: [u8; 4],
    /// BMAPS and BMAP: the BW-RAM block at $6000-$7FFF of each side.
    pub(super) snes_window: u8,
    pub(super) window: u8,
    /// Write protection: SBWE, CBWE, BWPA, SIWP, CIWP.
    pub(super) snes_ram_unlocked: bool,
    pub(super) ram_unlocked: bool,
    pub(super) protected_size: u8,
    pub(super) snes_iram_writable: u8,
    pub(super) iram_writable: u8,
    /// DCNT, CDMA, SDA, DDA, DTC.
    pub(super) dma_control: u8,
    pub(super) conversion: u8,
    pub(super) dma_source: u32,
    pub(super) dma_target: u32,
    pub(super) dma_count: u16,
    /// Type 1 conversion is feeding the SNES's DMA.
    pub(super) converting: bool,
    pub(super) conversion_line: u8,
    /// BBF: bitmap bytes hold 2-bit pixels instead of 4-bit ones.
    pub(super) two_bit_pixels: bool,
    pub(super) pixels: [u8; 16],
    pub(super) math: Arithmetic,
    pub(super) reader: BitReader,
}

state_fields!(Sa1Bus: control, snes_control, snes_flags, snes_enable, flags, enable, reset_vector,
    nmi_vector, irq_vector, snes_nmi_vector, snes_irq_vector, timer, rom_banks, snes_window, window,
    snes_ram_unlocked, ram_unlocked, protected_size, snes_iram_writable, iram_writable, dma_control,
    conversion, dma_source, dma_target, dma_count, converting, conversion_line, two_bit_pixels,
    pixels, math, reader);

/// The programmable timer: a private beam position.
#[derive(Default)]
pub struct Timer {
    control: u8,
    h_target: u16,
    v_target: u16,
    line: u16,
    /// SA-1 clock at which the current line began.
    line_start: i32,
    /// Position latched by reading $2302.
    latched_h: u16,
    latched_v: u16,
    /// Clock up to which matches have been looked for.
    checked: i32,
    pal: bool,
}

state_fields!(Timer: control, h_target, v_target, line, line_start, latched_h, latched_v, checked,
    pal);

const LINEAR: u8 = 0x80;

impl Timer {
    fn line_clocks(&self) -> i32 {
        if self.control & LINEAR != 0 {
            2048
        } else {
            1364
        }
    }

    fn lines(&self) -> u16 {
        match (self.control & LINEAR != 0, self.pal) {
            (true, _) => 512,
            (false, true) => 312,
            (false, false) => 262,
        }
    }

    fn match_position(&self) -> Option<i32> {
        let (use_h, use_v) = (self.control & 1 != 0, self.control & 2 != 0);
        let h = if use_h {
            i32::from(self.h_target) * 4
        } else {
            0
        };
        let on_line = !use_v || self.line == self.v_target;
        ((use_h || use_v) && on_line && h < self.line_clocks()).then_some(self.line_start + h)
    }

    /// Moves the beam to `clock`; true if it passed a match.
    fn advance(&mut self, clock: i32) -> bool {
        let mut matched = false;
        loop {
            if let Some(at) = self.match_position() {
                matched |= at > self.checked && at <= clock;
            }
            let line_end = self.line_start + self.line_clocks();
            if clock < line_end {
                break;
            }
            self.line_start = line_end;
            self.line = (self.line + 1) % self.lines();
            // A match on the first clock of the line must still count.
            self.checked = line_end - 1;
        }
        self.checked = clock;
        matched
    }

    /// Next clock at which `advance` can find something.
    fn next_event(&self) -> Option<i32> {
        if self.control & 3 == 0 {
            return None;
        }
        match self.match_position() {
            Some(at) if at > self.checked => Some(at),
            _ => Some(self.line_start + self.line_clocks()),
        }
    }

    fn restart(&mut self, clock: i32) {
        (self.line, self.line_start, self.checked) = (0, clock, clock);
    }

    fn shift(&mut self, clocks: i32) {
        self.line_start += clocks;
        self.checked += clocks;
    }

    fn latch(&mut self, clock: i32) {
        self.latched_h = ((clock - self.line_start) / 4) as u16;
        self.latched_v = self.line;
    }
}

impl Bus for Sa1Bus {
    const INTERNAL: i32 = 2;

    fn slow_clocks(address: u32) -> i32 {
        let window = address & 0x40_8000 == 0 && address & 0xE000 == 0x6000;
        if window || (0x40_0000..0x70_0000).contains(&address) {
            4
        } else {
            2
        }
    }

    fn read(sa1: &mut Processor<Self>, address: u32) -> u8 {
        sa1.read_memory(address)
    }

    fn write(sa1: &mut Processor<Self>, address: u32, value: u8) {
        sa1.write_memory(address, value);
    }

    fn peek_code(sa1: &mut Processor<Self>, address: u32) -> u8 {
        if address & 0x40_0000 == 0 && address & 0xFE00 == 0x2200 {
            (address >> 8) as u8
        } else {
            sa1.read_memory(address)
        }
    }

    fn read_vector(sa1: &mut Processor<Self>, vector: u16) -> u16 {
        match vector {
            NMI_VECTOR | NMI_VECTOR_EMULATION => sa1.bus.nmi_vector,
            IRQ_VECTOR if sa1.taking_interrupt => sa1.bus.irq_vector,
            IRQ_VECTOR_EMULATION if sa1.taking_interrupt => sa1.bus.irq_vector,
            _ => sa1.read16_bank0(vector),
        }
    }
}

impl Sa1 {
    pub fn new_chip(cart: &Cartridge) -> Box<Self> {
        let mut sa1 = Self::with_bus(MemoryMap::empty(cart), Sa1Bus::default());
        sa1.bus.timer.pal = cart.pal;
        Box::new(sa1)
    }

    /// The reset line of the cartridge: the chip stops and waits for the SNES to start it.
    pub fn reset_chip(&mut self, snes: &mut MemoryMap) {
        let pal = self.bus.timer.pal;
        self.bus = Sa1Bus {
            control: 0x20,
            rom_banks: [0, 1, 2, 3],
            protected_size: 0x0F,
            ..Sa1Bus::default()
        };
        self.bus.timer.pal = pal;
        self.reset_registers();
        self.clock = 0;
        self.map_all(snes);
    }

    /// Runs the chip for a number of master clocks. The console's memory is swapped in.
    pub fn run_for(&mut self, clocks: i32) {
        while self.clock < clocks {
            if self.bus.timer.advance(self.clock) {
                self.raise(TIMER);
            }
            self.take_interrupts();
            self.next_event = match self.bus.timer.next_event() {
                Some(at) => at.clamp(self.clock + 1, clocks.max(self.clock + 1)),
                None => clocks,
            };
            if self.waiting || self.stopped || self.bus.control & 0x60 != 0 {
                self.clock = self.next_event;
            } else {
                self.run_to_event();
            }
        }
        self.clock -= clocks;
        self.idle.shift_clock(-clocks);
        self.bus.timer.shift(-clocks);
    }

    /// Raises interrupts towards the SA-1.
    pub(super) fn raise(&mut self, sources: u8) {
        self.bus.flags |= sources;
        self.request_event_check();
    }

    fn take_interrupts(&mut self) {
        let active = self.bus.flags & self.bus.enable;
        if active == 0 || self.bus.control & 0x60 != 0 {
            return;
        }
        if active & NMI != 0 && self.bus.control & NMI != 0 {
            self.bus.control &= !NMI;
            self.interrupt(NMI_VECTOR, NMI_VECTOR_EMULATION);
        } else if active & (FROM_SNES | TIMER | DMA_DONE) != 0 {
            self.waiting = false;
            if !self.cpu.irq_off {
                self.taking_interrupt = true;
                self.interrupt(IRQ_VECTOR, IRQ_VECTOR_EMULATION);
                self.taking_interrupt = false;
            }
        }
    }

    /// Whether the chip pulls the SNES's IRQ line.
    pub fn pulls_irq(&self) -> bool {
        self.bus.snes_flags & self.bus.snes_enable & 0xA0 != 0
    }

    /// SNES vectors replaced by SNV and SIV.
    pub fn snes_vector(&self, vector: u16) -> Option<u16> {
        match vector {
            NMI_VECTOR if self.bus.snes_control & 0x10 != 0 => Some(self.bus.snes_nmi_vector),
            IRQ_VECTOR if self.bus.snes_control & 0x40 != 0 => Some(self.bus.snes_irq_vector),
            _ => None,
        }
    }

    /// $2300-$23FF as the SNES sees it.
    pub fn read_snes_register(&self, register: u16) -> Option<u8> {
        (register == 0x2300).then_some(self.bus.snes_flags & 0xA0 | self.bus.snes_control & 0x5F)
    }

    /// $2200-$22FF written by the SNES.
    pub fn write_snes_register(&mut self, snes: &mut MemoryMap, register: u16, value: u8) {
        self.idle.dirty = true;
        match register {
            0x2200 => self.write_control(value),
            0x2201 => self.bus.snes_enable = value,
            0x2202 => self.bus.snes_flags &= !(value & 0xA0),
            0x2203 | 0x2204 => set_byte(&mut self.bus.reset_vector, register & 1 == 0, value),
            0x2205 | 0x2206 => set_byte(&mut self.bus.nmi_vector, register & 1 == 0, value),
            0x2207 | 0x2208 => set_byte(&mut self.bus.irq_vector, register & 1 == 0, value),
            0x2220..=0x2223 => {
                self.bus.rom_banks[usize::from(register & 3)] = value;
                self.map_rom(snes);
            }
            0x2224 => self.bus.snes_window = value & 0x1F,
            0x2226 => {
                self.bus.snes_ram_unlocked = value & 0x80 != 0;
                self.map_ram();
            }
            0x2228 => {
                self.bus.protected_size = value & 0x0F;
                self.map_ram();
            }
            0x2229 => self.bus.snes_iram_writable = value,
            0x2231..=0x2237 => self.write_dma_register(register, value),
            _ => {}
        }
    }

    fn write_control(&mut self, value: u8) {
        let started = self.bus.control & 0x20 != 0 && value & 0x20 == 0;
        self.bus.control = value;
        if started {
            self.reset_registers();
            self.cpu.pc = self.bus.reset_vector;
        }
        if value & (FROM_SNES | NMI) != 0 {
            self.raise(value & (FROM_SNES | NMI));
        }
    }

    pub(super) fn read_register(&mut self, register: u16) -> u8 {
        match register {
            0x2301 => self.bus.flags & 0xF0 | self.bus.control & 0x0F,
            0x2302..=0x2305 => {
                self.idle.dirty = true;
                if register == 0x2302 {
                    if self.bus.timer.advance(self.clock) {
                        self.raise(TIMER);
                    }
                    self.bus.timer.latch(self.clock);
                }
                let timer = &self.bus.timer;
                let value = if register < 0x2304 {
                    timer.latched_h
                } else {
                    timer.latched_v
                };
                (value >> ((register & 1) * 8)) as u8
            }
            0x2306..=0x230A => self.bus.math.read(register - 0x2306),
            0x230B => u8::from(self.bus.math.overflow) << 7,
            0x230C | 0x230D => {
                self.idle.dirty = true;
                self.read_bits(register & 1 != 0)
            }
            0x230E => 0x23,
            _ => (register >> 8) as u8,
        }
    }

    pub(super) fn write_register(&mut self, register: u16, value: u8) {
        let high = register & 1 != 0;
        match register {
            0x2209 => {
                self.bus.snes_control = value;
                self.bus.snes_flags |= value & 0x80;
            }
            0x220A => {
                self.bus.enable = value;
                self.request_event_check();
            }
            0x220B => self.bus.flags &= !(value & 0xF0),
            0x220C | 0x220D => set_byte(&mut self.bus.snes_nmi_vector, high, value),
            0x220E | 0x220F => set_byte(&mut self.bus.snes_irq_vector, high, value),
            0x2210..=0x2215 => self.write_timer(register, value),
            0x2225 => {
                self.bus.window = value;
                self.map_window();
            }
            0x2227 => {
                self.bus.ram_unlocked = value & 0x80 != 0;
                self.map_ram();
            }
            0x222A => {
                self.bus.iram_writable = value;
                self.map_ram();
            }
            0x2230..=0x2239 => self.write_dma_register(register, value),
            0x223F => self.bus.two_bit_pixels = value & 0x80 != 0,
            0x2240..=0x224F => self.write_pixel(usize::from(register & 0xF), value),
            0x2250..=0x2254 => self.bus.math.write(register - 0x2250, value),
            0x2258..=0x225B => self.bus.reader.write(register - 0x2258, value),
            _ => {}
        }
    }

    fn write_timer(&mut self, register: u16, value: u8) {
        if self.bus.timer.advance(self.clock) {
            self.raise(TIMER);
        }
        let timer = &mut self.bus.timer;
        let high = register & 1 != 0;
        match register {
            0x2210 => timer.control = value,
            0x2211 => timer.restart(self.clock),
            0x2212 | 0x2213 => set_byte(&mut timer.h_target, high, value),
            _ => set_byte(&mut timer.v_target, high, value),
        }
        timer.h_target &= 0x1FF;
        timer.v_target &= 0x1FF;
        self.request_event_check();
    }

    pub fn sync_state(&mut self, snes: &mut MemoryMap, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.cpu);
        self.cpu.pb &= 0xFF_0000;
        self.cpu.db &= 0xFF_0000;
        self.cpu.apply_index_width();
        codec.item(&mut self.clock);
        codec.item(&mut self.waiting);
        codec.item(&mut self.stopped);
        self.bus.sync(codec);
        // Values from a damaged file must not make loops run for ages.
        const FAR: i32 = 1 << 16;
        self.clock = self.clock.clamp(-FAR, FAR);
        let timer = &mut self.bus.timer;
        timer.line_start = timer.line_start.clamp(-FAR, FAR);
        timer.checked = timer.checked.clamp(-FAR, FAR);
        self.idle.dirty = true;
        self.map_all(snes);
    }
}

pub(super) fn set_byte(word: &mut u16, high: bool, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[usize::from(high)] = value;
    *word = u16::from_le_bytes(bytes);
}
