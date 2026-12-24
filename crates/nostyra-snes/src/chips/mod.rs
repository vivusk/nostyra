//! Coprocessors inside cartridges.
//!
//! A chip sees the console only through this module: the CPU's register path asks it
//! first, DMA may take its bytes from it, and it may hold the IRQ line.

mod arm;
mod calendar;
mod cx4;
mod cx4_cpu;
mod cx4_tables;
mod dsp1;
mod dsp1_math;
mod dsp1_projection;
mod dsp2;
mod dsp3;
mod dsp3_board;
mod dsp3_decoder;
mod dsp3_tables;
mod dsp_port;
mod gsu;
mod gsu_blocks;
mod gsu_decoder;
mod gsu_memory;
mod gsu_opcodes;
mod gsu_plot;
mod gsu_steps;
#[cfg(test)]
mod gsu_tests;
mod nec_board;
mod obc1;
mod rtc4513;
mod sa1;
mod sa1_dma;
mod sa1_math;
mod sa1_memory;
mod sdd1;
mod sdd1_decoder;
mod spc7110;
mod spc7110_decoder;
mod spc7110_math;
mod srtc;
mod st010;
mod st010_tables;
mod st018;
#[cfg(test)]
pub(crate) mod tests;
mod upd77;

use crate::cartridge::{Cartridge, ChipKind};
use crate::console::Console;
use crate::memory_map::{DspPort, MemoryMap, CHIP_RAM_AT};
use crate::state_codec::{StateCodec, StateItem};

pub use calendar::set_host_time;

/// Master clocks a chip may lag behind when the main CPU reads memory it shares.
pub(crate) const SHARED_LAG: i32 = 48;

#[derive(Default)]
pub enum Chip {
    #[default]
    None,
    Cx4(Box<cx4::Cx4>),
    Dsp1(Box<dsp1::Dsp1>),
    Dsp2(Box<dsp2::Dsp2>),
    Dsp3(Box<dsp3::Dsp3>),
    /// DSP-4 and ST011.
    Nec(Box<nec_board::NecBoard>),
    Obc1,
    Sa1(Box<sa1::Sa1>),
    Sdd1(sdd1::Sdd1),
    Spc7110(Box<spc7110::Spc7110>),
    Srtc(srtc::Srtc),
    St010(Box<st010::St010>),
    St018(Box<st018::St018>),
    SuperFx(Box<gsu::Gsu>),
}

/// A chip that feeds a DMA transfer instead of the memory at the source address.
pub enum DmaSource {
    Sa1(sa1_dma::TileSource),
    Sdd1(sdd1::Unpacked),
}

impl DmaSource {
    #[inline]
    pub fn next(&mut self, map: &MemoryMap) -> u8 {
        match self {
            Self::Sa1(tiles) => tiles.next(map),
            Self::Sdd1(unpacked) => unpacked.next(),
        }
    }
}

impl Chip {
    /// Whether the chip will not raise an interrupt on its own.
    pub fn stays_quiet(&self) -> bool {
        match self {
            Self::Cx4(chip) => !chip.is_running(),
            Self::SuperFx(chip) => !chip.may_interrupt(),
            Self::Sa1(_) => false,
            _ => true,
        }
    }
}

/// Banks with the system area: $00-$3F and $80-$BF below $8000.
fn system_offset(address: u32) -> Option<u16> {
    (address & 0x40_8000 == 0).then_some(address as u16)
}

impl Console {
    /// Battery-backed memory of the cartridge's real-time clock; empty without one.
    pub fn clock_memory(&mut self) -> &mut [u8] {
        match &mut self.bus.chip {
            Chip::Srtc(chip) => &mut chip.battery,
            Chip::Spc7110(chip) => chip.clock_memory().unwrap_or_default(),
            _ => &mut [],
        }
    }

    pub(crate) fn install_chip(&mut self, cart: &Cartridge) {
        self.bus.chip = match cart.chip {
            ChipKind::Cx4 => Chip::Cx4(cx4::Cx4::new()),
            ChipKind::Dsp1 => {
                dsp_port::map_pages(&mut self.map, cart);
                Chip::Dsp1(dsp1::Dsp1::new())
            }
            ChipKind::Dsp2 => {
                dsp_port::map_pages(&mut self.map, cart);
                Chip::Dsp2(dsp2::Dsp2::new())
            }
            ChipKind::Dsp3 => {
                dsp_port::map_pages(&mut self.map, cart);
                Chip::Dsp3(dsp3::Dsp3::new())
            }
            ChipKind::Dsp4 => {
                dsp_port::map_pages(&mut self.map, cart);
                Chip::Nec(nec_board::NecBoard::new(cart))
            }
            ChipKind::St011 => {
                nec_board::map_st011_pages(&mut self.map);
                Chip::Nec(nec_board::NecBoard::new(cart))
            }
            ChipKind::Obc1 => {
                obc1::map_pages(&mut self.map);
                // Its registers are part of the RAM and start out with all bits set.
                self.map.sram_mut().fill(0xFF);
                Chip::Obc1
            }
            ChipKind::Sa1 => Chip::Sa1(sa1::Sa1::new_chip(cart)),
            ChipKind::Sdd1 => Chip::Sdd1(sdd1::Sdd1::default()),
            ChipKind::SuperFx => Chip::SuperFx(gsu::Gsu::new(cart.rom.len(), cart.sram_size)),
            ChipKind::Spc7110 => Chip::Spc7110(spc7110::Spc7110::new(false)),
            ChipKind::Spc7110Rtc => Chip::Spc7110(spc7110::Spc7110::new(true)),
            ChipKind::Srtc => Chip::Srtc(srtc::Srtc::default()),
            ChipKind::St010 => {
                st010::map_pages(&mut self.map);
                Chip::St010(st010::St010::new())
            }
            ChipKind::St018 => Chip::St018(st018::St018::new(&cart.firmware)),
            ChipKind::None => Chip::None,
        };
    }

    pub(crate) fn reset_chip(&mut self) {
        (self.bus.chip_clock, self.bus.chip_due, self.bus.chip_irq) = (0, 0, false);
        match &mut self.bus.chip {
            Chip::Cx4(chip) => *chip = cx4::Cx4::new(),
            Chip::Sa1(chip) => chip.reset_chip(&mut self.map),
            Chip::Sdd1(chip) => chip.reset(&mut self.map),
            Chip::Spc7110(chip) => chip.reset(&mut self.map),
            Chip::Srtc(chip) => chip.reset(),
            Chip::SuperFx(chip) => chip.reset(&mut self.map),
            Chip::Dsp1(chip) => chip.reset(),
            Chip::Dsp2(chip) => **chip = *dsp2::Dsp2::new(),
            Chip::Dsp3(chip) => chip.reset(),
            Chip::Nec(chip) => chip.reset(),
            Chip::St018(chip) => chip.reset(),
            Chip::None | Chip::Obc1 | Chip::St010(_) => {}
        }
    }

    /// Lets a chip with its own processor catch up with the main CPU.
    pub(crate) fn sync_chip(&mut self) {
        self.sync_chip_to(self.clock);
    }

    /// Lets it catch up with the last scanline event.
    pub(crate) fn sync_due_chip(&mut self) {
        self.sync_chip_to(self.bus.chip_due);
    }

    fn sync_chip_to(&mut self, time: i32) {
        let elapsed = time - self.bus.chip_clock;
        if elapsed <= 0 {
            return;
        }
        self.bus.chip_clock = time;
        match &mut self.bus.chip {
            Chip::Sa1(chip) => {
                std::mem::swap(&mut self.map.data, &mut chip.map.data);
                chip.run_for(elapsed);
                std::mem::swap(&mut self.map.data, &mut chip.map.data);
            }
            Chip::Cx4(chip) => chip.run_for(&self.map, elapsed),
            Chip::SuperFx(chip) => chip.run_for(&mut self.map, elapsed),
            Chip::Nec(chip) => chip.run_for(&mut self.map, elapsed),
            Chip::St018(chip) => chip.run_for(elapsed),
            _ => return,
        }
        // Those two share no memory with the CPU that it could read without asking them.
        self.idle.dirty |= !matches!(self.bus.chip, Chip::Cx4(_) | Chip::SuperFx(_));
        self.update_chip_irq();
    }

    /// At a scanline event. A chip that cannot interrupt the CPU may go on lagging behind.
    pub(crate) fn sync_chip_at_event(&mut self) {
        self.bus.chip_due = self.clock;
        match &self.bus.chip {
            Chip::None => self.bus.chip_clock = self.clock,
            Chip::SuperFx(chip) if !chip.may_interrupt() => {}
            _ => self.sync_chip(),
        }
    }

    /// Before touching memory shared with a running chip. Tiny lags are left alone: they
    /// only shift the two processors by less than an instruction or two.
    #[inline]
    fn sync_shared(&mut self) {
        self.idle.dirty = true;
        if self.clock - self.bus.chip_clock.max(self.bus.chip_due) > SHARED_LAG {
            self.sync_chip();
        } else {
            self.sync_due_chip();
        }
    }

    fn update_chip_irq(&mut self) {
        let irq = match &self.bus.chip {
            Chip::Cx4(chip) => chip.pulls_irq(),
            Chip::Sa1(chip) => chip.pulls_irq(),
            Chip::SuperFx(chip) => chip.pulls_irq(),
            _ => false,
        };
        if irq && !self.bus.chip_irq {
            self.request_event_check();
        }
        self.bus.chip_irq = irq;
    }

    /// Reads a chip register; `None` if the address is not the chip's.
    pub(crate) fn read_chip(&mut self, address: u32) -> Option<u8> {
        let offset = system_offset(address);
        match &mut self.bus.chip {
            Chip::None | Chip::St010(_) => None,
            Chip::Cx4(_) => {
                self.sync_shared();
                let Chip::Cx4(chip) = &self.bus.chip else {
                    return None;
                };
                chip.read(address)
            }
            Chip::Dsp1(chip) => dsp_port::read(self.map.dsp_port(address)?, || chip.read()),
            Chip::Dsp2(chip) => dsp_port::read(self.map.dsp_port(address)?, || chip.read()),
            Chip::Dsp3(chip) => Some(match self.map.dsp_port(address)? {
                DspPort::Data => chip.read(),
                DspPort::Status => chip.status(),
            }),
            Chip::Nec(chip) => {
                let port = chip.port(&self.map, address)?;
                self.sync_chip();
                let Chip::Nec(chip) = &mut self.bus.chip else {
                    return None;
                };
                Some(chip.read(port))
            }
            Chip::St018(_) => {
                self.sync_chip();
                let Chip::St018(chip) = &mut self.bus.chip else {
                    return None;
                };
                chip.read(offset?)
            }
            Chip::Obc1 => obc1::read(&self.map, offset?),
            Chip::Sa1(_) => {
                self.sync_shared();
                let Chip::Sa1(chip) = &self.bus.chip else {
                    return None;
                };
                chip.read_from_snes(&self.map, address)
            }
            Chip::Sdd1(chip) => chip.read(offset?),
            Chip::Spc7110(chip) => chip.read(&self.map, address),
            Chip::Srtc(chip) => chip.read(offset?),
            Chip::SuperFx(_) => self.read_gsu(address),
        }
    }

    /// Writes a chip register; false if the address is not the chip's.
    pub(crate) fn write_chip(&mut self, address: u32, value: u8) -> bool {
        match &self.bus.chip {
            Chip::Cx4(_) => return self.write_cx4(address, value),
            Chip::Sa1(_) => return self.write_sa1(address, value),
            Chip::SuperFx(_) => return self.write_gsu(address, value),
            Chip::Dsp1(_) | Chip::Dsp2(_) | Chip::Dsp3(_) => return self.write_dsp(address, value),
            Chip::Spc7110(_) => return self.write_spc7110(address, value),
            Chip::Nec(_) => return self.write_nec(address, value),
            Chip::St018(_) => self.sync_chip(),
            Chip::St010(chip) => return chip.write(&mut self.map, address, value),
            _ => {}
        }
        let Some(offset) = system_offset(address) else {
            return false;
        };
        match &mut self.bus.chip {
            Chip::Obc1 => obc1::write(&mut self.map, offset, value),
            Chip::Sdd1(chip) => chip.write(&mut self.map, offset, value),
            Chip::Srtc(chip) => chip.write(offset, value),
            Chip::St018(chip) => chip.write(offset, value),
            _ => false,
        }
    }

    fn write_spc7110(&mut self, address: u32, value: u8) -> bool {
        match &mut self.bus.chip {
            Chip::Spc7110(chip) => chip.write(&mut self.map, address, value),
            _ => false,
        }
    }

    fn write_cx4(&mut self, address: u32, value: u8) -> bool {
        self.sync_chip();
        let Chip::Cx4(chip) = &mut self.bus.chip else {
            return false;
        };
        let handled = chip.write(&self.map, address, value);
        self.update_chip_irq();
        handled
    }

    fn write_sa1(&mut self, address: u32, value: u8) -> bool {
        self.sync_shared();
        let Chip::Sa1(chip) = &mut self.bus.chip else {
            return false;
        };
        let handled = chip.write_from_snes(&mut self.map, address, value);
        self.update_chip_irq();
        handled
    }

    fn write_dsp(&mut self, address: u32, value: u8) -> bool {
        match (self.map.dsp_port(address), &mut self.bus.chip) {
            (None, _) => return false,
            (Some(DspPort::Data), Chip::Dsp1(chip)) => chip.write(value),
            (Some(DspPort::Data), Chip::Dsp2(chip)) => chip.write(value),
            (Some(DspPort::Data), Chip::Dsp3(chip)) => chip.write(value),
            _ => {}
        }
        true
    }

    fn write_nec(&mut self, address: u32, value: u8) -> bool {
        self.sync_chip();
        let Chip::Nec(chip) = &mut self.bus.chip else {
            return false;
        };
        let Some(port) = chip.port(&self.map, address) else {
            return false;
        };
        chip.write(port, value);
        true
    }

    fn read_gsu(&mut self, address: u32) -> Option<u8> {
        self.sync_shared();
        let Chip::SuperFx(chip) = &mut self.bus.chip else {
            return None;
        };
        if let Some(at) = chip.ram_offset(address) {
            return Some(self.map.data[at]);
        }
        let register = system_offset(address).filter(|r| (0x3000..0x3500).contains(r))?;
        let value = chip.read(register);
        self.idle.polled |= register == gsu::STATUS && chip.is_running();
        self.update_chip_irq();
        Some(value)
    }

    fn write_gsu(&mut self, address: u32, value: u8) -> bool {
        self.sync_chip();
        let Chip::SuperFx(chip) = &mut self.bus.chip else {
            return false;
        };
        if let Some(at) = chip.ram_offset(address) {
            self.map.data[at] = value;
            return true;
        }
        let Some(register) = system_offset(address).filter(|r| (0x3000..0x3500).contains(r)) else {
            return false;
        };
        chip.write(&mut self.map, register, value);
        self.update_chip_irq();
        true
    }

    /// An interrupt vector supplied by the chip instead of the ROM.
    pub(crate) fn chip_vector(&mut self, vector: u16) -> Option<u16> {
        match &self.bus.chip {
            Chip::Cx4(chip) => chip.snes_vector(vector),
            Chip::Sa1(chip) => chip.snes_vector(vector),
            Chip::SuperFx(chip) => chip.snes_vector(vector),
            _ => None,
        }
    }

    /// Asks whether the chip takes over a DMA channel that reads `count` bytes from
    /// `address`. `finish_chip_dma` ends the transfer.
    pub(crate) fn chip_dma_source(
        &mut self,
        channel: usize,
        address: u32,
        count: usize,
    ) -> Option<DmaSource> {
        self.sync_chip();
        match &mut self.bus.chip {
            Chip::Sa1(chip) => chip.tile_source(address).map(DmaSource::Sa1),
            Chip::Sdd1(chip) => chip
                .start_dma(channel)
                .then(|| DmaSource::Sdd1(chip.unpack(&self.map, address, count))),
            _ => None,
        }
    }

    pub(crate) fn finish_chip_dma(&mut self, source: DmaSource) {
        if let (Chip::Sdd1(chip), DmaSource::Sdd1(unpacked)) = (&mut self.bus.chip, source) {
            chip.keep(unpacked);
        }
    }

    pub(crate) fn sync_chip_state(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.bus.chip_clock);
        codec.item(&mut self.bus.chip_irq);
        self.bus.chip_due = self.bus.chip_clock;
        // A damaged file must not make the chip run for ages to catch up.
        self.bus.chip_clock = self.bus.chip_clock.clamp(self.clock - 0x1_0000, self.clock);
        match &mut self.bus.chip {
            Chip::None | Chip::Obc1 | Chip::St010(_) => {}
            Chip::Cx4(chip) => chip.sync_state(codec),
            Chip::Dsp1(chip) => chip.sync_state(codec),
            Chip::Dsp2(chip) => chip.sync(codec),
            Chip::Dsp3(chip) => chip.sync(codec),
            Chip::Nec(chip) => chip.sync_state(&mut self.map, codec),
            Chip::St018(chip) => chip.sync_state(codec),
            Chip::Sa1(chip) => {
                let iram = CHIP_RAM_AT..CHIP_RAM_AT + 0x800;
                codec.bytes(&mut self.map.data[iram]);
                chip.sync_state(&mut self.map, codec);
            }
            Chip::Sdd1(chip) => {
                chip.sync(codec);
                chip.map_banks(&mut self.map);
            }
            Chip::Spc7110(chip) => chip.sync_state(&mut self.map, codec),
            Chip::Srtc(chip) => chip.sync(codec),
            Chip::SuperFx(chip) => chip.sync_state(&mut self.map, codec),
        }
    }
}
