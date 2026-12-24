//! CPU-side registers: interrupts, controllers, multiplier, WRAM port ($2180-$2183,
//! $4016-$421F).

use crate::console::Console;

const HBLANK_START: i32 = 1096;
const HBLANK_END: i32 = 4;
/// Scanlines the automatic controller read keeps its busy flag up.
const AUTO_JOYPAD_LINES: u16 = 3;
const CPU_VERSION: u8 = 2;

pub struct CpuIo {
    /// Controller states for this frame, B in bit 15.
    pub pads: [u16; 2],
    pub auto_pads: [u16; 2],
    pub serial: [u16; 2],
    pub strobe: bool,
    pub nmitimen: u8,
    pub nmi_flag: bool,
    pub nmi_pending: bool,
    /// The pending NMI still lets one instruction through.
    pub nmi_delayed: bool,
    pub irq_flag: bool,
    pub irq_done_on_line: bool,
    pub h_time: u16,
    pub v_time: u16,
    pub in_vblank: bool,
    pub hdma_enabled: u8,
    pub wram_address: u32,
    pub multiplicand: u8,
    pub dividend: u16,
    pub quotient: u16,
    pub product: u16,
    pub wrio: u8,
}

impl Default for CpuIo {
    fn default() -> Self {
        Self {
            pads: [0; 2],
            auto_pads: [0; 2],
            serial: [0; 2],
            strobe: false,
            nmitimen: 0,
            nmi_flag: false,
            nmi_pending: false,
            nmi_delayed: false,
            irq_flag: false,
            irq_done_on_line: false,
            h_time: 0x1FF,
            v_time: 0x1FF,
            in_vblank: false,
            hdma_enabled: 0,
            wram_address: 0,
            multiplicand: 0xFF,
            dividend: 0xFFFF,
            quotient: 0,
            product: 0,
            wrio: 0xFF,
        }
    }
}

impl CpuIo {
    /// Clock of the H/V-timer IRQ on `line`, if it is still to come there.
    #[inline(always)]
    pub fn irq_position(&self, line: u16) -> Option<i32> {
        let mode = self.nmitimen >> 4 & 3;
        if mode == 0 || self.irq_done_on_line || (mode & 2 != 0 && line != self.v_time) {
            return None;
        }
        // H=0 fires a little after the line starts, other positions 3.5 dots late.
        let h = if mode & 1 != 0 {
            i32::from(self.h_time)
        } else {
            0
        };
        (h < 340).then_some(if h == 0 { 10 } else { h * 4 + 14 })
    }

    /// Whether the timer can interrupt somewhere on `line`.
    pub fn has_irq_on(&self, line: u16) -> bool {
        let mode = self.nmitimen >> 4 & 3;
        mode != 0 && (mode & 2 == 0 || line == self.v_time)
    }

    pub fn raise_irq(&mut self) {
        self.irq_flag = true;
        self.irq_done_on_line = true;
    }

    fn request_nmi(&mut self) {
        self.nmi_pending = true;
        self.nmi_delayed = true;
    }

    pub fn enter_vblank(&mut self) {
        self.in_vblank = true;
        self.nmi_flag = true;
        if self.nmitimen & 0x80 != 0 {
            self.request_nmi();
        }
        if self.nmitimen & 1 != 0 {
            self.auto_pads = self.pads;
        }
    }

    pub fn leave_vblank(&mut self) {
        self.in_vblank = false;
        self.nmi_flag = false;
    }

    pub fn read_wram_port(&mut self, memory: &[u8]) -> u8 {
        let value = memory[self.wram_address as usize];
        self.wram_address = (self.wram_address + 1) & 0x1_FFFF;
        value
    }

    pub fn write_wram_port(&mut self, memory: &mut [u8], value: u8) {
        memory[self.wram_address as usize] = value;
        self.wram_address = (self.wram_address + 1) & 0x1_FFFF;
    }

    pub fn set_wram_address(&mut self, byte: u8, value: u8) {
        let shift = u32::from(byte) * 8;
        let address = self.wram_address & !(0xFF << shift) | u32::from(value) << shift;
        self.wram_address = address & 0x1_FFFF;
    }

    fn read_serial(&mut self, port: usize) -> u8 {
        if self.strobe {
            return (self.pads[port] >> 15) as u8;
        }
        let bit = (self.serial[port] >> 15) as u8;
        // After 16 reads a standard controller returns ones.
        self.serial[port] = self.serial[port] << 1 | 1;
        bit
    }
}

impl Console {
    pub(crate) fn read_cpu_register(&mut self, register: u16) -> u8 {
        let word_byte = |value: u16, high: u16| (value >> (high * 8)) as u8;
        match register {
            0x4016 | 0x4017 => {
                self.idle.dirty = true;
                let port = usize::from(register & 1);
                self.bus.io.read_serial(port) | if port == 1 { 0x1C } else { 0 }
            }
            0x4210 => {
                let flag = std::mem::take(&mut self.bus.io.nmi_flag);
                self.idle.dirty |= flag;
                u8::from(flag) << 7 | 0x40 | CPU_VERSION
            }
            0x4211 => {
                let flag = std::mem::take(&mut self.bus.io.irq_flag);
                self.idle.dirty |= flag;
                u8::from(flag) << 7 | 0x42
            }
            0x4212 => self.read_blanking_status(),
            0x4213 => self.bus.io.wrio,
            0x4214 | 0x4215 => word_byte(self.bus.io.quotient, register & 1),
            0x4216 | 0x4217 => word_byte(self.bus.io.product, register & 1),
            0x4218..=0x421B => word_byte(
                self.bus.io.auto_pads[usize::from(register >> 1 & 1)],
                register & 1,
            ),
            0x421C..=0x421F => 0,
            0x4300..=0x437F => {
                self.idle.dirty = true; // HDMA moves them
                self.bus.dma[usize::from(register >> 4 & 7)].read(register as u8 & 0xF)
            }
            _ => 0x42,
        }
    }

    /// $4212 changes with time alone: tells the idle-loop skip when.
    fn read_blanking_status(&mut self) -> u8 {
        let change = if self.clock < HBLANK_END {
            HBLANK_END
        } else if self.clock < HBLANK_START {
            HBLANK_START
        } else {
            i32::MAX
        };
        self.idle.limit = Some(self.idle.limit.map_or(change, |at| at.min(change)));
        self.idle.polled = true;
        let hblank = !(HBLANK_END..HBLANK_START).contains(&self.clock);
        let vblank_line = self.bus.ppu.visible_lines() + 1;
        let reading_pads = self.bus.io.nmitimen & 1 != 0
            && (vblank_line..vblank_line + AUTO_JOYPAD_LINES).contains(&self.bus.line);
        u8::from(self.bus.io.in_vblank) << 7 | u8::from(hblank) << 6 | 2 | u8::from(reading_pads)
    }

    pub(crate) fn write_cpu_register(&mut self, register: u16, value: u8) {
        let set_low = |word: &mut u16| *word = *word & 0xFF00 | u16::from(value);
        let set_high = |word: &mut u16| *word = *word & 0xFF | u16::from(value) << 8;
        match register {
            0x4016 => {
                let strobe = value & 1 != 0;
                if self.bus.io.strobe && !strobe {
                    self.bus.io.serial = self.bus.io.pads;
                }
                self.bus.io.strobe = strobe;
            }
            0x4200 => {
                // Turning NMI on while its flag is up triggers it at once.
                if value & !self.bus.io.nmitimen & 0x80 != 0 && self.bus.io.nmi_flag {
                    self.bus.io.request_nmi();
                }
                self.bus.io.nmitimen = value;
                if value & 0x30 == 0 {
                    self.bus.io.irq_flag = false;
                }
                self.request_event_check();
                self.skip_missed_irq();
            }
            0x4201 => {
                if self.bus.io.wrio & 0x80 != 0 && value & 0x80 == 0 {
                    self.bus.ppu.latch_counters(self.clock);
                }
                self.bus.io.wrio = value;
            }
            0x4202 => self.bus.io.multiplicand = value,
            0x4203 => {
                self.bus.io.product = u16::from(self.bus.io.multiplicand) * u16::from(value);
                self.bus.io.quotient = u16::from(value);
            }
            0x4204 => set_low(&mut self.bus.io.dividend),
            0x4205 => set_high(&mut self.bus.io.dividend),
            0x4206 => {
                let divisor = u16::from(value);
                let dividend = self.bus.io.dividend;
                self.bus.io.quotient = dividend.checked_div(divisor).unwrap_or(0xFFFF);
                self.bus.io.product = dividend.checked_rem(divisor).unwrap_or(dividend);
            }
            0x4207..=0x420A => {
                match register {
                    0x4207 => set_low(&mut self.bus.io.h_time),
                    0x4208 => set_high(&mut self.bus.io.h_time),
                    0x4209 => set_low(&mut self.bus.io.v_time),
                    _ => set_high(&mut self.bus.io.v_time),
                }
                self.bus.io.h_time &= 0x1FF;
                self.bus.io.v_time &= 0x1FF;
                self.request_event_check();
                self.skip_missed_irq();
            }
            0x420B => self.run_dma(value),
            0x420C => self.bus.io.hdma_enabled = value,
            0x420D => self.set_fast_rom(value & 1 != 0),
            0x4300..=0x437F => {
                self.bus.dma[usize::from(register >> 4 & 7)].write(register as u8 & 0xF, value);
            }
            _ => {}
        }
    }

    /// A timer position the beam already passed on this line waits for the next match.
    fn skip_missed_irq(&mut self) {
        self.bus.io.irq_done_on_line = false;
        if self
            .bus
            .io
            .irq_position(self.bus.line)
            .is_some_and(|at| at < self.clock)
        {
            self.bus.io.irq_done_on_line = true;
        }
    }
}
