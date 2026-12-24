//! Everything the processor can reach. Plain memory is found through a table of 4 KiB
//! pages; the rest comes through `read_slow` and `write_slow`.

use crate::cartridge::{Cartridge, ROM_BANK};
use crate::copy_units::{BlockCopy, SpriteCopy};
use crate::idle_loop::WaitLoop;
use crate::mapper::{Mapper, RamWindow};
use crate::ppu::Ppu;
use crate::ppu_timing::{Look, NEVER};
use crate::serial::Serial;
use crate::sound::{Model, Sound};
use crate::timer::Timer;

/// Clocks per second.
pub const CLOCK_RATE: u64 = 4_194_304;
pub const WRAM_BANK: usize = 0x1000;
pub const WRAM: usize = 8 * WRAM_BANK;
/// Page table entry that leads outside of memory for every address, also after wrapping.
const NOT_MEMORY: u32 = 0x8000_0000;

pub const TIMER_IRQ: u8 = 4;
pub const SERIAL_IRQ: u8 = 8;
pub const JOYPAD_IRQ: u8 = 16;

pub struct Bus {
    /// ROM, then work RAM, then cartridge RAM.
    pub mem: Vec<u8>,
    /// Added to an address, wrapping, these give its place in `mem`.
    pub read_map: [u32; 16],
    pub write_map: [u32; 16],
    /// Where the file begins in the ROM.
    pub file_start: usize,
    pub wram_at: usize,
    pub ram_at: usize,
    pub hram: [u8; 127],

    /// Time in clocks of 4.19 MHz since power-on.
    pub clock: u64,
    /// The processor stops for `run_events` at this time.
    pub next_event: u64,
    /// Stop after every instruction.
    pub single_step: bool,
    /// Clocks per machine cycle: 4, or 2 at double speed.
    pub cycle: u64,
    /// The current frame ends here at the latest.
    pub frame_end: u64,
    pub frame_done: bool,
    /// Values read since the last look may change by themselves after this time.
    pub steady_until: u64,
    /// The last loop of the program, in case it only waits.
    pub wait: WaitLoop,
    /// The instruction after EI is running.
    pub enabling: bool,

    pub irq_flags: u8,
    pub irq_enable: u8,
    /// Interrupts are allowed.
    pub ime: bool,
    pub halted: bool,

    pub color: bool,
    pub wram_bank: u8,
    /// The program asked for the other speed.
    pub speed_armed: bool,
    pub infrared: u8,
    pub scratch: [u8; 4],
    /// Pressed buttons: right, left, up, down, A, B, Select, Start.
    pub buttons: u8,
    pub button_lines: u8,

    pub timer: Timer,
    pub serial: Serial,
    pub ppu: Ppu,
    pub sound: Sound,
    pub mapper: Mapper,
    pub sprite_copy: SpriteCopy,
    pub block_copy: BlockCopy,
}

impl Bus {
    pub fn new(cartridge: &Cartridge) -> Self {
        let color = cartridge.color;
        let mut mem = cartridge.rom.clone();
        let wram_at = mem.len();
        let ram_at = wram_at + WRAM;
        mem.resize(ram_at, 0);
        mem.resize(ram_at + cartridge.ram_size, 0xFF);
        Self {
            mem,
            read_map: [NOT_MEMORY; 16],
            write_map: [NOT_MEMORY; 16],
            file_start: cartridge.file_start,
            wram_at,
            ram_at,
            hram: [0; 127],
            clock: 0,
            next_event: 0,
            single_step: false,
            cycle: 4,
            frame_end: 0,
            frame_done: false,
            steady_until: NEVER,
            wait: WaitLoop::new(),
            enabling: false,
            irq_flags: 0,
            irq_enable: 0,
            ime: false,
            halted: false,
            color,
            wram_bank: 1,
            speed_armed: false,
            infrared: 0,
            scratch: [0; 4],
            buttons: 0,
            button_lines: 0x30,
            timer: Timer::new(),
            serial: Serial::default(),
            ppu: Ppu::new(color),
            sound: Sound::new(if color { Model::Color } else { Model::GameBoy }),
            mapper: Mapper::new(cartridge),
            sprite_copy: SpriteCopy::default(),
            block_copy: BlockCopy::default(),
        }
    }

    /// Fills the page tables from the bank registers.
    pub fn map_memory(&mut self) {
        let (low, high) = self.mapper.rom_banks();
        self.map_rom(0, low);
        self.map_rom(4, high);
        let (read, write) = match self.mapper.ram_window() {
            RamWindow::Ram { at, writable } => {
                let entry = entry(self.ram_at + at, 0xA);
                (entry, if writable { entry } else { NOT_MEMORY })
            }
            RamWindow::Closed | RamWindow::Chip => (NOT_MEMORY, NOT_MEMORY),
        };
        self.read_map[0xA..0xC].fill(read);
        self.write_map[0xA..0xC].fill(write);
        let bank = self.upper_wram();
        for (page, at) in [(0xC, 0), (0xD, bank), (0xE, 0)] {
            let entry = entry(self.wram_at + at, page);
            self.read_map[page] = entry;
            self.write_map[page] = entry;
        }
    }

    fn map_rom(&mut self, page: usize, at: usize) {
        debug_assert!(at.is_multiple_of(ROM_BANK));
        self.read_map[page..page + 4].fill(entry(at, page));
    }

    /// Offset in work RAM of the bank at 0xD000.
    fn upper_wram(&self) -> usize {
        usize::from(self.wram_bank & 7).max(1) * WRAM_BANK
    }

    /// Reads anything at a given time.
    #[inline(always)]
    pub fn read(&mut self, address: u16, clock: u64) -> u8 {
        let at = self.read_map[usize::from(address >> 12)].wrapping_add(address.into());
        match self.mem.get(at as usize) {
            Some(&value) => value,
            None => self.read_slow(address, clock),
        }
    }

    /// Writes anything. The processor may have to wait: returns the time after the write.
    #[inline(always)]
    pub fn write(&mut self, address: u16, value: u8, clock: u64) -> u64 {
        let at = self.write_map[usize::from(address >> 12)].wrapping_add(address.into());
        match self.mem.get_mut(at as usize) {
            Some(slot) => {
                *slot = value;
                clock
            }
            None => self.write_slow(address, value, clock),
        }
    }

    #[inline(never)]
    pub fn read_slow(&mut self, address: u16, clock: u64) -> u8 {
        match address {
            0xFF80..=0xFFFE => self.hram[usize::from(address & 0x7F)],
            0xFF00.. => self.read_io(address as u8, clock),
            0x8000..=0x9FFF => {
                let time = self.look_at_picture(Look::Memory, clock);
                self.ppu.read_vram(address, time)
            }
            0xF000..=0xFDFF => {
                self.mem[self.wram_at + self.upper_wram() + usize::from(address & 0xFFF)]
            }
            0xFE00.. => {
                let time = self.look_at_picture(Look::Memory, clock);
                if self.sprite_copy.is_busy(clock) {
                    self.steady_until = clock;
                    return 0xFF;
                }
                self.ppu.read_oam(address, time)
            }
            0xA000..=0xBFFF if self.mapper.ram_window() == RamWindow::Chip => {
                self.steady_until = clock;
                let value = self
                    .mapper
                    .read_chip(address, &self.mem[self.ram_at..], clock);
                self.map_memory();
                value
            }
            _ => 0xFF,
        }
    }

    /// The value depends on where the beam is. Returns when the chip is looked at.
    pub fn look_at_picture(&mut self, look: Look, clock: u64) -> u64 {
        // Reads look a little after their machine cycle has begun.
        let time = if self.cycle == 4 { clock + 1 } else { clock };
        let change = self.ppu.next_change_of(look, time);
        let steady = change.saturating_sub(time - clock);
        self.steady_until = self.steady_until.min(steady);
        time
    }

    #[inline(never)]
    pub fn write_slow(&mut self, address: u16, value: u8, clock: u64) -> u64 {
        match address {
            0xFF80..=0xFFFE => self.hram[usize::from(address & 0x7F)] = value,
            0xFF00.. => return self.write_io(address as u8, value, clock),
            0x0000..=0x7FFF => {
                self.mapper.write(address, value);
                self.map_memory();
            }
            0x8000..=0x9FFF => self.ppu.write_vram(address, value, clock),
            0xF000..=0xFDFF => {
                let at = self.wram_at + self.upper_wram() + usize::from(address & 0xFFF);
                self.mem[at] = value;
            }
            0xFE00.. => {
                if !self.sprite_copy.is_busy(clock) {
                    self.change_picture(clock, |ppu| ppu.write_oam(address, value, clock));
                    self.reschedule();
                }
            }
            0xA000..=0xBFFF if self.mapper.ram_window() == RamWindow::Chip => {
                let ram = &mut self.mem[self.ram_at..];
                self.mapper.write_chip(address, value, ram, clock);
                self.map_memory();
            }
            _ => {}
        }
        clock
    }

    /// How long an interrupt has to be there to end HALT with the next machine cycle.
    pub fn wake_delay(&self) -> u64 {
        match (self.color, self.cycle) {
            (true, 4) => 4,
            (true, _) => 3,
            (false, _) => 2,
        }
    }

    pub fn pending_irqs(&self) -> u8 {
        self.irq_flags & self.irq_enable & 0x1F
    }

    /// The reset button: all but the cartridge's RAM and clock starts afresh.
    pub fn reset(&mut self) {
        self.mapper.reset();
        self.mem[self.wram_at..self.ram_at].fill(0);
        self.hram = [0; 127];
        self.next_event = 0;
        self.cycle = 4;
        (self.irq_flags, self.irq_enable) = (0, 0);
        (self.ime, self.halted) = (false, false);
        self.wram_bank = 1;
        self.speed_armed = false;
        self.infrared = 0;
        self.scratch = [0; 4];
        self.button_lines = 0x30;
        self.timer = Timer::new();
        self.serial = Serial::default();
        // Video memory stays in its place: frontends know the address.
        let ppu = std::mem::replace(&mut self.ppu, Ppu::new(self.color));
        self.ppu.vram = ppu.vram;
        self.ppu.vram.fill(0);
        self.sound = Sound::new(self.model());
        self.sprite_copy = SpriteCopy::default();
        self.block_copy = BlockCopy::default();
    }

    /// Times that only a damaged state can have would keep catch-up loops busy for ages.
    pub fn repair_times(&mut self) {
        let now = &mut self.clock;
        *now = (*now).clamp(1 << 20, 1 << 60);
        let (clock, frame) = (*now, crate::ppu_timing::FRAME);
        if self.ppu.is_on() {
            let near = |time: &mut u64| *time = (*time).clamp(clock - 2 * frame, clock);
            near(&mut self.ppu.beam.start);
            near(&mut self.ppu.beam.seen);
            let next = &mut self.ppu.beam.next_vblank;
            *next = (*next).clamp(clock - frame, clock + 2 * frame);
        } else {
            self.ppu.beam.next_vblank = NEVER;
        }
        self.timer.repair_times(clock);
        self.serial.repair_times(clock, &self.timer);
        self.sound.repair_times(clock);
    }

    fn model(&self) -> Model {
        if self.color {
            Model::Color
        } else {
            Model::GameBoy
        }
    }

    /// Call after anything that can move an event or raise an interrupt.
    pub fn reschedule(&mut self) {
        self.irq_flags |= std::mem::take(&mut self.ppu.beam.raised);
        self.next_event = if self.single_step || self.ime && self.pending_irqs() != 0 {
            0
        } else {
            self.frame_end
                .min(self.ppu.next_event())
                .min(self.timer.next_reload)
                .min(self.serial.done)
                .min(self.block_copy.next)
                .min(self.sprite_copy.next)
        };
    }

    /// Runs what is due at `self.clock`.
    pub fn run_events(&mut self) {
        let clock = self.clock;
        if self.timer.settle(clock) {
            self.irq_flags |= TIMER_IRQ;
        }
        if self.serial.settle(clock) {
            self.irq_flags |= SERIAL_IRQ;
        }
        if self.ppu.run_events(clock) || clock >= self.frame_end {
            self.frame_done = true;
        }
        if clock >= self.sprite_copy.next {
            self.copy_sprites();
        }
        if clock >= self.block_copy.next {
            self.copy_in_hblank();
        }
        self.reschedule();
    }

    pub fn set_buttons(&mut self, buttons: u8) {
        let before = self.button_inputs();
        self.buttons = buttons;
        if before & !self.button_inputs() != 0 {
            self.irq_flags |= JOYPAD_IRQ;
        }
    }

    /// The four input lines; pressed buttons of a selected group pull them down.
    pub fn button_inputs(&self) -> u8 {
        let mut pressed = 0;
        if self.button_lines & 0x10 == 0 {
            pressed |= self.buttons & 0xF;
        }
        if self.button_lines & 0x20 == 0 {
            pressed |= self.buttons >> 4;
        }
        !pressed & 0xF
    }

    pub fn wram(&mut self) -> &mut [u8] {
        let size = if self.color { WRAM } else { 2 * WRAM_BANK };
        &mut self.mem[self.wram_at..self.wram_at + size]
    }

    pub fn cartridge_ram(&mut self) -> &mut [u8] {
        &mut self.mem[self.ram_at..]
    }
}

/// Table entry that puts `at` at the start of a page.
fn entry(at: usize, page: usize) -> u32 {
    (at as u32).wrapping_sub((page as u32) << 12)
}
