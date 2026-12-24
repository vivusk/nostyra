//! MMC5 (ExROM). Its sound is in `expansion_audio`, its ways to fetch tiles are in
//! `ppu_tile_source`.

use nostyra_core_kit::state_fields;

use super::{Board, PpuAccess, Timer};
use crate::banks::{Banks, EXTRA_RAM_PAGE, FILL_PAGE, UNMAPPED_PAGE};
use crate::ppu::{Ppu, RENDERING, TALL_SPRITES};
use crate::ppu_tile_source::{Source, Split};

const ROM: u8 = 0x80;

pub struct Mmc5 {
    prg_mode: u8,
    chr_mode: u8,
    protection: [u8; 2],
    /// What the extra RAM is for: 0 nametable, 1 attributes for every tile, 2 RAM, 3 ROM.
    extra_mode: u8,
    tables: u8,
    fill: [u8; 2],
    /// 0x6000 (RAM only), then 0x8000 to 0xE000.
    prg: [u8; 5],
    /// Eight banks for sprites, then four for the background when sprites are tall.
    chr: [u16; 12],
    chr_high: u8,
    tall_sprites: bool,
    split: [u8; 3],
    irq_line: u8,
    irq_on: bool,
    irq_pending: bool,
    /// Lines drawn since rendering began in this frame.
    lines: u16,
    factors: [u8; 2],
}

state_fields!(Mmc5: prg_mode, chr_mode, protection, extra_mode, tables, fill, prg, chr, chr_high,
    tall_sprites, split, irq_line, irq_on, irq_pending, lines, factors);

impl Default for Mmc5 {
    fn default() -> Self {
        Self {
            prg_mode: 3,
            chr_mode: 0,
            protection: [0; 2],
            extra_mode: 0,
            tables: 0,
            fill: [0; 2],
            prg: [0, 0, 0, 0, 0xFF],
            chr: [0; 12],
            chr_high: 0,
            tall_sprites: false,
            split: [0; 3],
            irq_line: 0,
            irq_on: false,
            irq_pending: false,
            lines: 0,
            factors: [0; 2],
        }
    }
}

impl Mmc5 {
    fn show_prg(&self, banks: &mut Banks) {
        let writable = self.protection == [2, 1];
        let page = |banks: &Banks, bank: u8| {
            if bank & ROM != 0 {
                return banks.rom_page((bank & 0x7F).into());
            }
            let bank = u32::from(bank & 7);
            // Line 2 selects one of two chips; those of 8 KiB have no use for the others.
            let page = match banks.size.prg_ram {
                1 if bank > 3 => UNMAPPED_PAGE,
                2 => banks.ram_page(bank >> 2),
                _ => banks.ram_page(bank),
            };
            banks.protected(page, !writable)
        };
        let [ram, a, b, c, d] = self.prg;
        let d = d | ROM;
        let slots = match self.prg_mode & 3 {
            0 => [d & !3, d & !3 | 1, d & !3 | 2, d | 3],
            1 => [b & !1, b | 1, d & !1, d | 1],
            2 => [b & !1, b | 1, c, d],
            _ => [a, b, c, d],
        };
        banks.prg[0] = page(banks, ram & 0x7F);
        for (slot, bank) in slots.into_iter().enumerate() {
            banks.prg[1 + slot] = page(banks, bank);
        }
    }

    fn show_chr(&self, banks: &mut Banks) {
        // The registers at the end of each group of 8, 4, 2 or 1 KiB count.
        let size = 8 >> (self.chr_mode & 3);
        let page = |banks: &Banks, set: &[u16], slot: usize| {
            let last = (slot | (size - 1)) % set.len();
            banks.chr_page(u32::from(set[last]) * size as u32 + (slot % size) as u32)
        };
        let (sprites, background) = self.chr.split_at(8);
        for slot in 0..8 {
            banks.sprite_chr[slot] = page(banks, sprites, slot);
            banks.chr[slot] = if self.tall_sprites {
                page(banks, background, slot)
            } else {
                banks.sprite_chr[slot]
            };
        }
    }
}

impl Board for Mmc5 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address {
            0x5100 => self.prg_mode = value,
            0x5101 => self.chr_mode = value,
            0x5102 | 0x5103 => self.protection[usize::from(address & 1)] = value & 3,
            0x5104 => self.extra_mode = value & 3,
            0x5105 => self.tables = value,
            0x5113..=0x5117 => self.prg[usize::from(address) - 0x5113] = value,
            0x5120..=0x512B => {
                let bank = u16::from(value) | u16::from(self.chr_high) << 8;
                self.chr[usize::from(address) - 0x5120] = bank;
            }
            0x5130 => self.chr_high = value & 3,
            0x5200..=0x5202 => self.split[usize::from(address) - 0x5200] = value,
            0x5203 => self.irq_line = value,
            0x5204 => self.irq_on = value & 0x80 != 0,
            0x5205 | 0x5206 => self.factors[usize::from(address) - 0x5205] = value,
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        let product = u16::from(self.factors[0]) * u16::from(self.factors[1]);
        match address {
            0x5205 => Some(product as u8),
            0x5206 => Some((product >> 8) as u8),
            _ => None,
        }
    }

    fn wants_ppu(&self) -> bool {
        true
    }

    fn ppu_access(&mut self, access: PpuAccess, ppu: &mut Ppu) -> Option<u8> {
        let drawing = ppu.rendering() && ppu.picture_line().is_some() && self.lines > 0;
        match access {
            PpuAccess::Read(0x5204) => {
                let pending = std::mem::take(&mut self.irq_pending);
                return Some(u8::from(pending) << 7 | u8::from(drawing) << 6);
            }
            PpuAccess::Read(address @ 0x5C00..=0x5FFF) if self.extra_mode >= 2 => {
                return Some(ppu.extra_ram()[usize::from(address & 0x3FF)]);
            }
            PpuAccess::Read(_) => {}
            PpuAccess::Write(0x2000, value) => self.tall_sprites = value & TALL_SPRITES != 0,
            PpuAccess::Write(0x2001, value) => {
                if value & RENDERING == 0 {
                    self.lines = 0;
                }
            }
            PpuAccess::Write(address @ (0x5106 | 0x5107), value) => {
                self.fill[usize::from(address & 1)] = value;
                ppu.fill_nametable(self.fill[0], self.fill[1] & 3);
            }
            PpuAccess::Write(address @ 0x5C00..=0x5FFF, value) if self.extra_mode < 3 => {
                // While it is used for the picture, it can only be written to during it.
                let value = if self.extra_mode == 2 || drawing {
                    value
                } else {
                    0
                };
                ppu.write_extra_ram(usize::from(address & 0x3FF), value);
            }
            PpuAccess::Write(..) => {}
        }
        None
    }

    fn banks(&self, banks: &mut Banks) {
        self.show_prg(banks);
        self.show_chr(banks);
        for (table, page) in banks.nametables.iter_mut().enumerate() {
            *page = match self.tables >> (table * 2) & 3 {
                2 => EXTRA_RAM_PAGE,
                3 => FILL_PAGE,
                own => own.into(),
            };
        }
        let [control, scroll, bank] = self.split;
        let split = (control & 0x80 != 0 && self.extra_mode < 2).then_some(Split {
            right_side: control & 0x40 != 0,
            first_column: control & 0x1F,
            scroll,
            bank,
        });
        let extended = self.extra_mode == 1;
        banks.source = if extended || split.is_some() {
            Source::Mmc5 {
                extended,
                bank_high: self.chr_high,
                split,
                chr_pages: banks.size.chr_rom.max(banks.size.chr_ram),
            }
        } else {
            Source::Plain
        };
    }

    fn timer(&self) -> Timer {
        Timer::Lines
    }

    fn count(&mut self, steps: u32) {
        // The first line starts the counter at 0, which is no line to interrupt at.
        let last = u32::from(self.lines) + steps;
        let line = u32::from(self.irq_line) + 1;
        self.irq_pending |= line > 1 && (u32::from(self.lines) + 1..=last).contains(&line);
        self.lines = last as u16;
    }

    fn picture_over(&mut self) {
        self.lines = 0;
        self.irq_pending = false;
    }

    fn steps_to_irq(&self) -> Option<u32> {
        let line = u16::from(self.irq_line) + 1;
        (self.irq_on && line > 1 && line > self.lines).then(|| (line - self.lines).into())
    }

    fn irq(&self) -> bool {
        self.irq_pending && self.irq_on
    }
}
