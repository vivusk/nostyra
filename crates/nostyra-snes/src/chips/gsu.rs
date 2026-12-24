//! SuperFX (GSU): a RISC processor that draws bitmaps into cartridge RAM.
//!
//! It is brought up to date at scanline events and when the main CPU touches its
//! registers or, while it runs, its RAM.

use crate::chips::gsu_blocks::Blocks;
use crate::chips::gsu_plot::PixelCache;
use crate::memory_map::{MemoryMap, MEMORY_SIZE, PAGE, ROM_AT, SRAM_AT};
use crate::state_codec::{state_fields, StateCodec, StateItem};

pub(super) type Memory = [u8; MEMORY_SIZE];

pub(super) const GO: u16 = 0x0020;
const IRQ: u16 = 0x8000;
const ROM_BUSY: u16 = 0x0040;
/// An instruction that does nothing: what the pipeline holds before a start.
const NOP: u8 = 0x01;
const VERSION: u8 = 4;
/// Low byte of the status register.
pub const STATUS: u16 = 0x3030;
/// SCMR: the GSU owns the ROM and the RAM.
pub(super) const OWNS_ROM: u8 = 0x10;
pub(super) const OWNS_RAM: u8 = 0x08;

pub struct Gsu {
    pub(super) r: [u16; 16],
    /// Program counter after the current instruction, unless it jumps.
    pub(super) next_pc: u16,
    /// Next instruction, already fetched: jumps take effect one instruction late.
    pub(super) pipeline: u8,
    pub(super) running: bool,
    irq: bool,
    pub(super) carry: bool,
    pub(super) overflow: bool,
    /// Zero is `zero == 0`, sign is bit 15 of `sign`.
    pub(super) zero: u16,
    pub(super) sign: u16,
    /// ALT1 and ALT2 in bits 0 and 1.
    pub(super) alt: u8,
    /// WITH came before: TO and FROM become moves.
    pub(super) with: bool,
    pub(super) source: u8,
    pub(super) target: u8,
    pub(super) program_bank: u8,
    pub(super) rom_bank: u8,
    pub(super) ram_bank: u8,
    pub(super) cache_base: u16,
    pub(super) screen_base: u8,
    pub(super) screen_mode: u8,
    /// CFGR and CLSR.
    config: u8,
    pub(super) fast_clock: bool,
    pub(super) color: u8,
    pub(super) plot_options: u8,
    /// Address of the last RAM access, for SBK.
    pub(super) ram_address: u16,
    pub(super) rom_buffer: u8,
    /// Low byte of a register write waiting for its high byte.
    latch: u8,
    pub(super) cache: [u8; 512],
    /// One bit per 16-byte line.
    pub(super) cache_valid: u32,
    /// The main CPU wrote into the cache since it was last emptied.
    pub(super) cache_uploaded: bool,
    pub(super) blocks: Blocks,
    pub(super) pixels: [PixelCache; 2],
    /// Time in master clocks, and when the ROM and RAM buffers are free again.
    pub(super) clock: i32,
    pub(super) rom_ready: i32,
    pub(super) ram_ready: i32,
    /// Clocks of an internal cycle and of a memory access.
    pub(super) cycle: i32,
    pub(super) access: i32,
    /// Extra clocks of the multiplications.
    pub(super) short_multiply: i32,
    pub(super) long_multiply: i32,
    pub(super) rom_mask: usize,
    pub(super) ram_mask: usize,
}

state_fields!(Gsu: r, next_pc, pipeline, running, irq, carry, overflow, zero, sign, alt, with, source,
    target, program_bank, rom_bank, ram_bank, cache_base, screen_base, screen_mode, config,
    fast_clock, color, plot_options, ram_address, rom_buffer, latch, cache, cache_valid, cache_uploaded,
    pixels,
    clock, rom_ready, ram_ready);

impl Gsu {
    pub fn new(rom_size: usize, ram_size: usize) -> Box<Self> {
        let mut gsu = Box::new(Self {
            r: [0; 16],
            next_pc: 0,
            pipeline: NOP,
            running: false,
            irq: false,
            carry: false,
            overflow: false,
            zero: 1,
            sign: 0,
            alt: 0,
            with: false,
            source: 0,
            target: 0,
            program_bank: 0,
            rom_bank: 0,
            ram_bank: 0,
            cache_base: 0,
            screen_base: 0,
            screen_mode: 0,
            config: 0,
            fast_clock: false,
            color: 0,
            plot_options: 0,
            ram_address: 0,
            rom_buffer: 0,
            latch: 0,
            cache: [0; 512],
            cache_valid: 0,
            cache_uploaded: false,
            blocks: Blocks::default(),
            pixels: Default::default(),
            clock: 0,
            rom_ready: 0,
            ram_ready: 0,
            cycle: 0,
            access: 0,
            short_multiply: 0,
            long_multiply: 0,
            rom_mask: rom_size.next_power_of_two().min(2 << 20) - 1,
            ram_mask: ram_size - 1,
        });
        gsu.update_speed();
        gsu
    }

    pub fn reset(&mut self, map: &mut MemoryMap) {
        let (rom_size, ram_size) = (self.rom_mask + 1, self.ram_mask + 1);
        *self = *Self::new(rom_size, ram_size);
        map_rom(map);
        self.map_ram(map);
    }

    /// Runs the chip for a number of master clocks.
    pub fn run_for(&mut self, map: &mut MemoryMap, clocks: i32) {
        if !self.running {
            self.clock = 0;
            return;
        }
        self.run::<false>(&mut map.data, clocks);
        if !self.running {
            self.map_ram(map);
        }
        self.rebase(clocks);
    }

    /// Runs ahead of the main CPU for up to `clocks`, but never through a STOP. Returns when
    /// that one is due. `rebase` has to follow for the clocks that really passed.
    pub fn run_to_stop(&mut self, map: &mut MemoryMap, clocks: i32) -> Option<i32> {
        self.run::<true>(&mut map.data, clocks);
        (self.clock < clocks).then_some(self.clock)
    }

    /// Moves the origin of time.
    pub fn rebase(&mut self, clocks: i32) {
        self.clock -= clocks;
        self.rom_ready -= clocks;
        self.ram_ready -= clocks;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn may_interrupt(&self) -> bool {
        self.running && self.config & 0x80 == 0
    }

    pub fn rom_busy(&self) -> bool {
        self.clock < self.rom_ready
    }

    /// While the GSU runs, RAM accesses of the main CPU go through the register path so
    /// that they can bring the chip up to date first.
    fn map_ram(&self, map: &mut MemoryMap) {
        let direct = !self.running;
        let mut set = |page: usize, offset: usize| {
            if direct {
                map.map_ram_page(page, SRAM_AT + (offset & self.ram_mask), 8, true);
            } else {
                map.unmap_page(page);
            }
        };
        for page in 0..0x20 {
            set(0x700 + page, page * PAGE);
            set(0xF00 + page, page * PAGE);
        }
        for bank in (0..0x40).chain(0x80..0xC0) {
            set(bank * 16 + 6, 0);
            set(bank * 16 + 7, PAGE);
        }
    }

    pub fn pulls_irq(&self) -> bool {
        self.irq && self.config & 0x80 == 0
    }

    /// While the GSU owns the ROM the main CPU reads a fixed pattern in its place, which
    /// sends interrupts to handlers in work RAM.
    pub fn snes_vector(&self, vector: u16) -> Option<u16> {
        let blocked = self.running && self.screen_mode & OWNS_ROM != 0;
        blocked.then_some(match vector & 0xF {
            0x4 => 0x0104,
            0xA => 0x0108,
            0xE => 0x010C,
            _ => 0x0100,
        })
    }

    /// Cartridge RAM as the main CPU sees it.
    pub fn ram_offset(&self, address: u32) -> Option<usize> {
        let offset = if address & 0x40_8000 == 0 && address & 0xE000 == 0x6000 {
            address & 0x1FFF
        } else if address & 0x7E_0000 == 0x70_0000 {
            address & 0x1_FFFF
        } else {
            return None;
        };
        Some(SRAM_AT + (offset as usize & self.ram_mask))
    }

    fn status(&self) -> u16 {
        u16::from(self.zero == 0) << 1
            | u16::from(self.carry) << 2
            | (self.sign >> 15) << 3
            | u16::from(self.overflow) << 4
            | if self.running { GO } else { 0 }
            | if self.rom_busy() { ROM_BUSY } else { 0 }
            | u16::from(self.alt) << 8
            | u16::from(self.with) << 12
            | if self.irq { IRQ } else { 0 }
    }

    /// $3000-$34FF read by the main CPU.
    pub fn read(&mut self, register: u16) -> u8 {
        let half = |word: u16| (word >> ((register & 1) * 8)) as u8;
        match register {
            0x3100..=0x32FF => self.cache[self.cache_index(register)],
            0x3000..=0x301F => half(self.r[usize::from(register >> 1 & 15)]),
            STATUS => half(self.status()),
            0x3031 => {
                let status = half(self.status());
                self.irq = false;
                status
            }
            0x3034 => self.program_bank,
            0x3036 => self.rom_bank,
            0x303B => VERSION,
            0x303C => self.ram_bank,
            0x303E | 0x303F => half(self.cache_base),
            _ => 0,
        }
    }

    fn cache_index(&self, register: u16) -> usize {
        usize::from(self.cache_base.wrapping_add(register - 0x3100) & 0x1FF)
    }

    /// $3000-$34FF written by the main CPU.
    pub fn write(&mut self, map: &mut MemoryMap, register: u16, value: u8) {
        match register {
            0x3000..=0x301F => {
                let index = usize::from(register >> 1 & 15);
                if register & 1 == 0 {
                    self.latch = value;
                    return;
                }
                self.r[index] = u16::from_le_bytes([self.latch, value]);
                match index {
                    14 => self.load_rom_buffer(&map.data),
                    15 => self.start(map),
                    _ => {}
                }
            }
            0x3030 => {
                self.zero = u16::from(value & 0x02 == 0);
                self.carry = value & 0x04 != 0;
                self.sign = u16::from(value & 0x08 != 0) << 15;
                self.overflow = value & 0x10 != 0;
                let running = u16::from(value) & GO != 0;
                if self.running && !running {
                    self.cache_base = 0;
                    self.empty_cache();
                }
                self.running = running;
                self.map_ram(map);
            }
            0x3031 => {
                self.alt = value & 3;
                self.with = value & 0x10 != 0;
                self.irq = value & 0x80 != 0;
            }
            0x3034 => {
                self.program_bank = value & 0x7F;
                self.empty_cache();
            }
            0x3037 => {
                self.config = value;
                self.update_speed();
            }
            0x3038 => self.screen_base = value,
            0x3039 => {
                self.fast_clock = value & 1 != 0;
                self.update_speed();
            }
            0x303A => self.screen_mode = value,
            0x3100..=0x32FF => {
                let at = self.cache_index(register);
                self.cache[at] = value;
                self.cache_uploaded = true;
                if at & 15 == 15 {
                    self.cache_valid |= 1 << ((register - 0x3100) >> 4);
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, map: &mut MemoryMap) {
        self.running = true;
        self.next_pc = self.r[15];
        (self.clock, self.rom_ready, self.ram_ready) = (0, 0, 0);
        self.map_ram(map);
    }

    /// The STOP instruction.
    pub(super) fn stop(&mut self) {
        self.running = false;
        self.irq = true;
        self.pipeline = NOP;
    }

    fn update_speed(&mut self) {
        (self.cycle, self.access) = if self.fast_clock { (1, 5) } else { (2, 6) };
        let fast_multiplier = self.config & 0x20 != 0;
        self.short_multiply = if fast_multiplier { 0 } else { self.cycle };
        self.long_multiply = self.cycle * if fast_multiplier { 3 } else { 7 };
    }

    pub fn sync_state(&mut self, map: &mut MemoryMap, codec: &mut StateCodec<'_>) {
        self.sync(codec);
        self.source &= 15;
        self.target &= 15;
        self.alt &= 3;
        self.program_bank &= 0x7F;
        self.rom_bank &= 0x7F;
        self.ram_bank &= 1;
        // Clocks from a damaged file must not make the catch-up loop run for ages.
        const FAR: i32 = 1 << 12;
        self.clock = self.clock.clamp(-FAR, FAR);
        self.rom_ready = self.rom_ready.clamp(-FAR, FAR);
        self.ram_ready = self.ram_ready.clamp(-FAR, FAR);
        self.update_speed();
        self.map_ram(map);
    }
}

/// Banks $40-$5F and $C0-$DF show the ROM without gaps.
fn map_rom(map: &mut MemoryMap) {
    for page in 0..0x200 {
        for base in [0x400, 0xC00] {
            map.map_rom_page(base + page, page * PAGE, map.rom_clocks(base));
        }
    }
}

/// ROM position of a GSU address in banks $00-$5F.
pub(super) fn rom_offset(bank: u8, address: u16) -> usize {
    if bank & 0x40 == 0 {
        usize::from(bank & 0x3F) << 15 | usize::from(address & 0x7FFF)
    } else {
        usize::from(bank & 0x1F) << 16 | usize::from(address)
    }
}

impl Gsu {
    #[inline(always)]
    pub(super) fn rom_byte(&self, memory: &Memory, bank: u8, address: u16) -> u8 {
        memory[(ROM_AT + (rom_offset(bank, address) & self.rom_mask)) & (MEMORY_SIZE - 1)]
    }

    #[inline(always)]
    pub(super) fn ram_at(&self, address: u16) -> usize {
        let offset = usize::from(self.ram_bank) << 16 | usize::from(address);
        (SRAM_AT + (offset & self.ram_mask)) & (MEMORY_SIZE - 1)
    }
}
