//! The main processor's registers in memory: who answers at which address.

use crate::bus::{bytes, quad};
use crate::console::Console;
use crate::ee::cpu::Quad;
use crate::gs::registers::csr;

pub const FIRST_VIF: u32 = 0x1000_3800;
pub const SECOND_VIF: u32 = 0x1000_3C00;

/// Numbers of the interrupt controller's lines.
pub mod irq {
    pub const GS: u32 = 0;
    pub const VBLANK: u32 = 2;
    pub const VBLANK_END: u32 = 3;
    pub const VIF0: u32 = 4;
    pub const VIF1: u32 = 5;
    pub const TIMER0: u32 = 9;
}

/// The interrupt controller and a few loose registers.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Loose {
    pub stat: u32,
    pub mask: u32,
    /// Registers that only keep what is written to them.
    pub gif_mode: u32,
    pub sif: [u32; 8],
    /// The memory controller's, which start-up code talks to.
    pub rdram: [u32; 2],
}

kept!(Loose {
    stat,
    mask,
    gif_mode,
    sif,
    rdram
});

impl Console {
    /// One of the interrupt controller's lines goes up.
    pub fn interrupt(&mut self, line: u32) {
        self.loose.stat |= 1 << line;
        if self.loose.mask >> line & 1 != 0 {
            self.look_soon();
        }
    }

    pub fn read_hardware(&mut self, at: u32, count: u32) -> u64 {
        let at = at & 0x1FFF_FFFF;
        match at >> 24 {
            0x10 if at >> 8 == 0x10_0020 => self.read_ipu(at) >> (at % 8 * 8),
            0x10 => {
                let word = self.read_register(at & !3);
                u64::from(word >> (at % 4 * 8))
            }
            0x11 => {
                let mut all = [0; 8];
                if let Some(memory) = self.unit_memory(at) {
                    let count = (count as usize).min(memory.len());
                    all[..count].copy_from_slice(&memory[..count]);
                }
                u64::from_le_bytes(all)
            }
            0x12 => self.read_screen(at & !7) >> (at % 8 * 8),
            _ => 0,
        }
    }

    pub fn write_hardware(&mut self, at: u32, count: u32, value: u64) {
        let at = at & 0x1FFF_FFFF;
        match at >> 24 {
            0x10 => {
                if count < 4 {
                    // Bytes and halves reach the whole register; the rest of it stays.
                    let shift = at % 4 * 8;
                    let mask = ((1u64 << (count * 8)) - 1) as u32;
                    let old = self.read_register(at & !3) & !(mask << shift);
                    let new = old | (value as u32 & mask) << shift;
                    return self.write_register(at & !3, new);
                }
                self.write_register(at & !3, value as u32);
            }
            0x11 => self.write_unit_memory(at, &value.to_le_bytes()[..count as usize]),
            0x12 if count == 8 => self.write_screen(at & !7, value),
            0x12 => {
                let old = match at & !7 {
                    // Writing ones does something here.
                    0x1200_1000 => 0,
                    at => self.screen_register(at).map_or(0, |register| *register),
                };
                let (shift, mask) = (at % 8 * 8, (1u64 << (count * 8)) - 1);
                self.write_screen(at & !7, old & !(mask << shift) | (value & mask) << shift);
            }
            _ => {}
        }
    }

    pub fn read_hardware_quad(&mut self, at: u32) -> Quad {
        match at & 0x1FFF_F000 {
            0x1000_5000 => {
                let mut data = [0; 16];
                let outgoing = self.gs.outgoing();
                let count = outgoing.len().min(16);
                data[..count].copy_from_slice(&outgoing[..count]);
                outgoing.drain(..count);
                quad(&data)
            }
            0x1000_7000 => quad(&self.take_from_ipu()),
            _ => Quad([self.read_hardware(at, 8), self.read_hardware(at + 8, 8)]),
        }
    }

    pub fn write_hardware_quad(&mut self, at: u32, value: Quad) {
        match at & 0x1FFF_F000 {
            0x1000_4000 => self.feed_vif(0, &bytes(value)),
            0x1000_5000 => self.feed_vif(1, &bytes(value)),
            0x1000_6000 => self.feed_third_path(&bytes(value)),
            0x1000_7000 => self.feed_ipu(&bytes(value)),
            _ => {
                self.write_hardware(at, 8, value.0[0]);
                if at >> 24 & 0x1F != 0x10 {
                    self.write_hardware(at + 8, 8, value.0[1]);
                }
            }
        }
    }

    /// Memory of the vector units from an address on.
    fn unit_memory(&mut self, at: u32) -> Option<&mut [u8]> {
        let place = at as usize & 0x3FFF;
        match at >> 14 & 3 {
            0 => self.vu0.code.get_mut(place & 0xFFF..),
            1 => self.vu0.data.get_mut(place & 0xFFF..),
            2 => self.vu1.code.get_mut(place..),
            _ => self.vu1.data.get_mut(place..),
        }
    }

    fn write_unit_memory(&mut self, at: u32, data: &[u8]) {
        let Some(memory) = self.unit_memory(at) else {
            return;
        };
        for (to, from) in memory.iter_mut().zip(data) {
            *to = *from;
        }
        if at >> 14 & 1 == 0 {
            let unit = (at >> 15 & 1) as usize;
            if unit == 0 {
                self.vu0.forget_code();
            } else {
                self.vu1.forget_code();
            }
            self.programs_changed(unit);
        }
    }

    fn read_register(&mut self, at: u32) -> u32 {
        self.wait_for_bus();
        if let Some((unit, register)) = Self::vif_register(at) {
            return self.read_vif(unit, register);
        }
        match at {
            0x1000_0000..=0x1000_1FFF => self.read_timer(at),
            0x1000_8000..=0x1000_E0FF => self.read_dma(at),
            0x1000_3020 => {
                let waits = self.third_path_waits();
                self.loose.gif_mode & 1
                    | u32::from(self.gif_masked) << 1
                    | u32::from(waits) << 6
                    | if waits { 0x1000_0000 } else { 0 }
            }
            0x1000_F000 => self.loose.stat,
            0x1000_F010 => self.loose.mask,
            0x1000_F200..=0x1000_F27F => self.loose.sif[at as usize >> 4 & 7],
            0x1000_F440 => 0,
            0x1000_F520 => self.dma.enable,
            _ => 0,
        }
    }

    fn write_register(&mut self, at: u32, value: u32) {
        self.wait_for_bus();
        if let Some((unit, register)) = Self::vif_register(at) {
            return self.write_vif(unit, register, value);
        }
        match at {
            0x1000_0000..=0x1000_1FFF => self.write_timer(at, value),
            0x1000_8000..=0x1000_E0FF => self.write_dma(at, value),
            0x1000_2000..=0x1000_20FF => self.write_ipu(at, value),
            0x1000_3000 if value & 1 != 0 => self.reset_third_path(),
            0x1000_3010 => {
                self.loose.gif_mode = value;
                self.run_third_path();
            }
            0x1000_F000 => self.loose.stat &= !value,
            0x1000_F010 => {
                self.loose.mask ^= value & 0x7FFF;
                self.look_soon();
            }
            // The serial port of the development machines: programs write messages to it.
            0x1000_F180 => self.said.push(value as u8),
            0x1000_F200..=0x1000_F27F => self.loose.sif[at as usize >> 4 & 7] = value,
            0x1000_F590 => {
                self.dma.enable = value;
                self.start_waiting_channels();
            }
            _ => {}
        }
    }

    fn screen_register(&mut self, at: u32) -> Option<&mut u64> {
        let private = &mut self.gs.private;
        Some(match at & 0x13F0 {
            0x0000 => &mut private.pmode,
            0x0010 => &mut private.smode1,
            0x0020 => &mut private.smode2,
            0x0070 => &mut private.dispfb[0],
            0x0080 => &mut private.display[0],
            0x0090 => &mut private.dispfb[1],
            0x00A0 => &mut private.display[1],
            0x00B0 => &mut private.extbuf,
            0x00C0 => &mut private.extdata,
            0x00D0 => &mut private.extwrite,
            0x00E0 => &mut private.bgcolor,
            0x1000 => &mut private.csr,
            0x1010 => &mut private.imr,
            0x1040 => &mut private.busdir,
            0x1080 => &mut private.siglblid,
            _ => return None,
        })
    }

    fn read_screen(&mut self, at: u32) -> u64 {
        if at == 0x1200_1000 {
            let line = self.now() / self.timing.line;
            if line != self.line_seen {
                self.gs.private.csr |= csr::HSYNC;
            }
            if self.gs.private.csr & csr::HSYNC == 0 {
                let next = (line + 1) * self.timing.line;
                self.holds_until = self.holds_until.min(next);
            }
            // The queue is empty; a revision and an identity as programs expect them.
            return self.gs.private.csr & 0x3FFF | 0x4000 | 0x551B_0000;
        }
        self.screen_register(at).map_or(0, |register| *register)
    }

    fn write_screen(&mut self, at: u32, value: u64) {
        match at {
            0x1200_1000 => {
                self.gs.private.csr &= !(value & 0x1F);
                if value & csr::HSYNC != 0 {
                    self.line_seen = self.now() / self.timing.line;
                }
            }
            _ => {
                if let Some(register) = self.screen_register(at) {
                    *register = value;
                }
            }
        }
    }

    /// Takes over the interrupts that the graphics chip asks for.
    pub fn look_at_screen(&mut self) {
        if std::mem::take(&mut self.gs.interrupt) {
            self.interrupt(irq::GS);
        }
        if self.gs.waits() {
            self.look_soon();
        }
    }
}
