//! SPC7110: banked data ROM, a decompressor that streams graphics into bank $50, a data
//! port with an address calculator, and a multiplier/divider.

use super::rtc4513::Rtc4513;
use super::spc7110_decoder::{Decoder, Source};
use super::spc7110_math::Math;
use crate::memory_map::{mirror, MemoryMap, PAGE, ROM_AT, SRAM_AT};
use crate::state_codec::{state_fields, StateCodec, StateItem};

/// The program ROM comes first in the file, the data ROM follows.
const DATA_ROM: usize = 0x10_0000;

/// The data ROM as the chip reads it.
struct DataRom<'a>(&'a [u8]);

impl<'a> DataRom<'a> {
    fn new(map: &'a MemoryMap) -> Self {
        Self(&map.data[ROM_AT..ROM_AT + map.rom_size][DATA_ROM.min(map.rom_size)..])
    }
}

impl Source for DataRom<'_> {
    #[inline]
    fn byte(&self, offset: u32) -> u8 {
        match self.0.len() {
            0 => 0,
            size => self.0[mirror(offset as usize, size)],
        }
    }
}

struct Registers {
    /// $4800-$480C as written.
    unpack: [u8; 13],
    /// $4810-$481A as written.
    port: [u8; 11],
    port_open: bool,
    sram_open: u8,
    banks: [u8; 4],
}

state_fields!(Registers: unpack, port, port_open, sram_open, banks);

pub struct Spc7110 {
    registers: Registers,
    decoder: Decoder,
    math: Math,
    rtc: Option<Rtc4513>,
}

// Offsets into `unpack`.
const DIRECTORY: usize = 1;
const ENTRY: usize = 4;
const SKIP: usize = 5;
const COUNTER: usize = 9;
const STATUS: usize = 12;
// Offsets into `port`.
const POINTER: usize = 1;
const ADJUST: usize = 4;
const STEP: usize = 6;
const MODE: usize = 8;

impl Spc7110 {
    pub fn new(with_clock: bool) -> Box<Self> {
        Box::new(Self {
            registers: Registers {
                unpack: [0; 13],
                port: [0; 11],
                port_open: false,
                sram_open: 0,
                banks: [0, 1, 2, 0],
            },
            decoder: Decoder::default(),
            math: Math::default(),
            rtc: with_clock.then(Rtc4513::default),
        })
    }

    /// Back to power-on, except for the clock.
    pub fn reset(&mut self, map: &mut MemoryMap) {
        let rtc = self.rtc.take();
        *self = *Self::new(false);
        self.rtc = rtc;
        self.map_pages(map);
    }

    pub fn sync_state(&mut self, map: &mut MemoryMap, codec: &mut StateCodec<'_>) {
        self.registers.sync(codec);
        self.decoder.sync(codec);
        self.decoder.check();
        self.math.sync(codec);
        if let Some(rtc) = &mut self.rtc {
            rtc.sync(codec);
        }
        self.map_pages(map);
    }

    /// The clock's battery-backed memory, if the cartridge has one.
    pub fn clock_memory(&mut self) -> Option<&mut [u8]> {
        self.rtc.as_mut().map(|rtc| &mut rtc.battery[..])
    }

    fn map_pages(&self, map: &mut MemoryMap) {
        for page in 0..0x1000usize {
            let (bank, row) = (page >> 4, page & 15);
            let clocks = map.rom_clocks(page);
            let below = ((bank & 0xF) << 16) | (row * PAGE);
            match bank {
                0x00..=0x3F | 0x80..=0xBF if row >= 8 => {
                    let offset = if bank & 0x30 == 0 {
                        below
                    } else {
                        self.data_offset(map, bank >> 4 & 3, below)
                    };
                    map.map_rom_page(page, offset, clocks);
                }
                0x00..=0x3F | 0x80..=0xBF if row >= 6 => {
                    if self.registers.sram_open & 0x80 != 0 {
                        map.map_ram_page(page, SRAM_AT + (row - 6) * PAGE, 8, true);
                    } else {
                        map.unmap_page(page);
                    }
                }
                0x40..=0x7D => map.unmap_page(page),
                0xC0..=0xCF => map.map_rom_page(page, below, clocks),
                0xD0..=0xFF => {
                    let offset = self.data_offset(map, bank >> 4 & 3, below);
                    map.map_rom_page(page, offset, clocks);
                }
                _ => {}
            }
        }
    }

    /// Offset in the whole ROM of a 1 MiB window's address.
    fn data_offset(&self, map: &MemoryMap, window: usize, below: usize) -> usize {
        let block = usize::from(self.registers.banks[window - 1] & 7);
        let size = map.rom_size.saturating_sub(DATA_ROM).max(PAGE);
        DATA_ROM + mirror(block << 20 | below, size)
    }

    pub fn read(&mut self, map: &MemoryMap, address: u32) -> Option<u8> {
        if address >> 16 & 0x7F == 0x50 {
            return Some(self.unpacked(map));
        }
        if address & 0x40_0000 != 0 {
            return None;
        }
        let offset = address as u16;
        Some(match offset {
            0x4800 => self.unpacked(map),
            0x480C => {
                let status = self.registers.unpack[STATUS];
                self.registers.unpack[STATUS] = 0;
                status
            }
            0x4801..=0x480B => self.registers.unpack[usize::from(offset - 0x4800)],
            0x4810 => self.read_port(map),
            0x4811..=0x4818 => self.registers.port[usize::from(offset - 0x4810)],
            0x481A => self.read_adjusted(map),
            0x4820..=0x482F => self.math.read(offset - 0x4820),
            0x4830 => self.registers.sram_open,
            0x4831..=0x4834 => self.registers.banks[usize::from(offset - 0x4831)],
            0x4840..=0x4842 => self.rtc.as_mut()?.read(offset - 0x4840),
            _ => return None,
        })
    }

    pub fn write(&mut self, map: &mut MemoryMap, address: u32, value: u8) -> bool {
        if address & 0x40_0000 != 0 {
            return false;
        }
        let offset = address as u16;
        match offset {
            0x4801..=0x480B => {
                self.registers.unpack[usize::from(offset - 0x4800)] = value;
                if offset == 0x4806 {
                    self.start_unpacking(map);
                }
            }
            0x4811..=0x4818 => self.write_port(offset - 0x4810, value),
            0x4820..=0x482F => self.math.write(offset - 0x4820, value),
            0x4830 => {
                self.registers.sram_open = value;
                self.map_pages(map);
            }
            0x4831..=0x4834 => {
                self.registers.banks[usize::from(offset - 0x4831)] = value;
                self.map_pages(map);
            }
            0x4840..=0x4842 => match &mut self.rtc {
                Some(rtc) => rtc.write(offset - 0x4840, value),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    fn unpacked(&mut self, map: &MemoryMap) -> u8 {
        let left = self.counter().wrapping_sub(1);
        self.registers.unpack[COUNTER..COUNTER + 2].copy_from_slice(&left.to_le_bytes());
        self.decoder.next(&DataRom::new(map))
    }

    fn counter(&self) -> u16 {
        u16::from_le_bytes([
            self.registers.unpack[COUNTER],
            self.registers.unpack[COUNTER + 1],
        ])
    }

    /// Looks up the compressed block in the directory and skips to the wanted offset.
    fn start_unpacking(&mut self, map: &MemoryMap) {
        let rom = DataRom::new(map);
        let unpack = &self.registers.unpack;
        let entry = long(&unpack[DIRECTORY..]).wrapping_add(u32::from(unpack[ENTRY]) * 4);
        let [mode, bytes @ ..] = [0, 1, 2, 3].map(|i| rom.byte(entry.wrapping_add(i)));
        let source = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
        let skip = u32::from(u16::from_le_bytes([unpack[SKIP], unpack[SKIP + 1]]));
        // Counted in rows of pixels, whose size depends on the depth.
        let skip = skip << (mode & 3);
        self.decoder = Decoder::new(mode & 3, source, &rom);
        for _ in 0..skip {
            self.decoder.next(&rom);
        }
        self.registers.unpack[STATUS] = 0x80;
    }

    fn adjustment(&self) -> u32 {
        let raw =
            u16::from_le_bytes([self.registers.port[ADJUST], self.registers.port[ADJUST + 1]]);
        extend(raw, self.registers.port[MODE] & 8 != 0)
    }

    fn read_port(&mut self, map: &MemoryMap) -> u8 {
        if !self.registers.port_open {
            return 0;
        }
        let mode = self.registers.port[MODE];
        let pointer = long(&self.registers.port[POINTER..]);
        let at = if mode & 2 != 0 {
            pointer.wrapping_add(self.adjustment())
        } else {
            pointer
        };
        let value = DataRom::new(map).byte(at & 0xFF_FFFF);
        let port = &self.registers.port;
        let step = if mode & 1 != 0 {
            extend(
                u16::from_le_bytes([port[STEP], port[STEP + 1]]),
                mode & 4 != 0,
            )
        } else {
            1
        };
        if mode & 0x10 != 0 {
            let adjust = self.adjustment().wrapping_add(step) as u16;
            self.registers.port[ADJUST..ADJUST + 2].copy_from_slice(&adjust.to_le_bytes());
        } else {
            self.move_pointer(step);
        }
        value
    }

    fn read_adjusted(&mut self, map: &MemoryMap) -> u8 {
        if !self.registers.port_open {
            return 0;
        }
        let at = long(&self.registers.port[POINTER..]).wrapping_add(self.adjustment());
        let value = DataRom::new(map).byte(at & 0xFF_FFFF);
        if self.registers.port[MODE] & 0x60 == 0x60 {
            self.move_pointer(self.adjustment());
        }
        value
    }

    fn move_pointer(&mut self, step: u32) {
        let moved = long(&self.registers.port[POINTER..]).wrapping_add(step);
        self.registers.port[POINTER..POINTER + 3].copy_from_slice(&moved.to_le_bytes()[..3]);
    }

    fn write_port(&mut self, register: u16, value: u8) {
        self.registers.port[usize::from(register)] = value;
        match register {
            3 if value != 0 => self.registers.port_open = true,
            4 if self.registers.port[MODE] & 0x60 == 0x20 => {
                let raw = self.registers.port[ADJUST];
                let step = if self.registers.port[MODE] & 8 != 0 {
                    i32::from(raw as i8) as u32
                } else {
                    u32::from(raw)
                };
                self.move_pointer(step);
            }
            5 if self.registers.port[MODE] & 0x60 == 0x40 => {
                self.move_pointer(self.adjustment());
            }
            _ => {}
        }
    }
}

fn extend(value: u16, signed: bool) -> u32 {
    if signed {
        i32::from(value as i16) as u32
    } else {
        u32::from(value)
    }
}

fn long(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}
