//! CPU-side registers: interrupts, controllers, multiplier, WRAM port ($2180-$2183,
//! $4016-$421F).

use crate::console::Console;

const HBLANK_START: i32 = 1096;
const HBLANK_END: i32 = 4;
/// Scanlines the automatic controller read keeps its busy flag up.
const AUTO_JOYPAD_LINES: u16 = 3;
const CPU_VERSION: u8 = 2;
/// Bits nobody drives keep the last byte on the bus: the high half of the port's address.
const OPEN_BUS: u8 = 0x40;
/// WRIO: which two controllers a multitap in port 2 shows, 2 and 3 or 4 and 5.
const TAP_SELECT: u8 = 0x80;
/// A controller that has sent all its buttons goes on with ones.
const SENT: u16 = 0xFFFF;

pub struct CpuIo {
    /// Controller states for this frame, B in bit 15.
    pub pads: [u16; 2],
    pub auto_pads: [u16; 2],
    pub serial: [u16; 2],
    /// A multitap is plugged into port 2: a setting of the frontend, not saved.
    pub multitap: bool,
    /// The same for the multitap's other controllers, 3 to 5. The automatic read has room
    /// for one more.
    pub tap_pads: [u16; 3],
    pub tap_serial: [u16; 3],
    pub tap_auto: u16,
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
            multitap: false,
            tap_pads: [0; 3],
            tap_serial: [0; 3],
            tap_auto: 0,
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
            self.read_pads();
        }
    }

    /// The automatic read latches every controller and shifts out those it can see. The
    /// multitap's other two stay ready to be read by hand.
    fn read_pads(&mut self) {
        self.latch_pads();
        self.auto_pads = self.serial;
        self.serial = [SENT; 2];
        self.tap_auto = 0;
        if self.multitap && self.wrio & TAP_SELECT != 0 {
            self.tap_auto = std::mem::replace(&mut self.tap_serial[0], SENT);
        } else if self.multitap {
            self.serial[1] = self.auto_pads[1];
            [_, self.auto_pads[1], self.tap_auto] = self.tap_serial;
            self.tap_serial[1..].fill(SENT);
        }
    }

    fn latch_pads(&mut self) {
        (self.serial, self.tap_serial) = (self.pads, self.tap_pads);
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
        if port == 1 && self.multitap {
            return self.read_multitap();
        }
        if self.strobe {
            return (self.pads[port] >> 15) as u8;
        }
        shift(&mut self.serial[port])
    }

    /// Two controllers at a time, on the port's two data lines. Each pair shifts only while
    /// it is selected.
    fn read_multitap(&mut self) -> u8 {
        if self.strobe {
            return 2; // how games find out that it is there
        }
        let [third, fourth, fifth] = &mut self.tap_serial;
        let (first, second) = if self.wrio & TAP_SELECT != 0 {
            (&mut self.serial[1], third)
        } else {
            (fourth, fifth)
        };
        shift(first) | shift(second) << 1
    }
}

/// Sends the next button of a controller.
fn shift(serial: &mut u16) -> u8 {
    let bit = (*serial >> 15) as u8;
    *serial = *serial << 1 | 1;
    bit
}

impl Console {
    /// Plugs a multitap with controllers 3 to 5 into port 2, or takes it out again.
    pub fn set_multitap(&mut self, pads: Option<[u16; 3]>) {
        self.bus.io.multitap = pads.is_some();
        self.bus.io.tap_pads = pads.unwrap_or_default();
    }

    pub(crate) fn read_cpu_register(&mut self, register: u16) -> u8 {
        let word_byte = |value: u16, high: u16| (value >> (high * 8)) as u8;
        match register {
            0x4016 | 0x4017 => {
                self.idle.dirty = true;
                let port = usize::from(register & 1);
                self.bus.io.read_serial(port) | OPEN_BUS | if port == 1 { 0x1C } else { 0 }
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
            0x421E | 0x421F => word_byte(self.bus.io.tap_auto, register & 1),
            0x421C | 0x421D => 0,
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
                    self.bus.io.latch_pads();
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

#[cfg(test)]
mod tests {
    use crate::chips::tests::console;
    use crate::console::Console;

    /// Buttons of controllers 1 to 5; the last four bits are always 0.
    const PADS: [u16; 5] = [0xA4A0, 0x9150, 0x5430, 0xE1D0, 0x62B0];

    fn plugged(multitap: bool) -> Console {
        let mut console = console(0x20, 2, 1, 1 << 16, |_| 0);
        console.bus.io.pads = [PADS[0], PADS[1]];
        console.set_multitap(multitap.then_some([PADS[2], PADS[3], PADS[4]]));
        console
    }

    /// Reads a port until 16 buttons are in; returns both data lines.
    fn read(console: &mut Console, port: u32) -> [u16; 2] {
        (0..16).fold([0; 2], |[first, second], _| {
            let byte = u16::from(console.read_bus(port));
            [first << 1 | byte & 1, second << 1 | byte >> 1 & 1]
        })
    }

    fn strobe(console: &mut Console) {
        console.write_bus(0x4016, 1);
        console.write_bus(0x4016, 0);
    }

    // What the ports answer here was compared with Snes9x byte for byte.

    #[test]
    fn a_multitap_shows_two_pairs_of_controllers() {
        let mut console = plugged(true);
        console.write_bus(0x4016, 1);
        // The way games find out that it is there: ones on the second line, then not.
        assert_eq!(read(&mut console, 0x4017), [0, 0xFFFF]);
        console.write_bus(0x4016, 0);
        console.write_bus(0x4201, 0x7F);
        assert_eq!(read(&mut console, 0x4017), [PADS[3], PADS[4]]);
        // The other pair has waited.
        console.write_bus(0x4201, 0xFF);
        assert_eq!(read(&mut console, 0x4017), [PADS[1], PADS[2]]);
        assert_eq!(read(&mut console, 0x4017), [0xFFFF; 2]);
        assert_eq!(read(&mut console, 0x4016), [PADS[0], 0]);
    }

    #[test]
    fn the_automatic_read_leaves_the_second_pair_for_the_program() {
        for selected in [0xFF, 0x7F] {
            let mut console = plugged(true);
            console.write_bus(0x4201, selected);
            console.write_bus(0x4200, 1);
            console.bus.io.enter_vblank();
            let auto = [0x4218, 0x421A, 0x421C, 0x421E]
                .map(|at| u16::from_le_bytes([console.read_bus(at), console.read_bus(at + 1)]));
            let (seen, left) = match selected {
                0xFF => ([PADS[1], PADS[2]], [PADS[3], PADS[4]]),
                _ => ([PADS[3], PADS[4]], [PADS[1], PADS[2]]),
            };
            assert_eq!(auto, [PADS[0], seen[0], 0, seen[1]]);
            assert_eq!(read(&mut console, 0x4017), [0xFFFF; 2]);
            console.write_bus(0x4201, selected ^ 0x80);
            assert_eq!(read(&mut console, 0x4017), left);
        }
    }

    #[test]
    fn without_a_multitap_only_two_controllers_answer() {
        let mut console = plugged(false);
        strobe(&mut console);
        console.write_bus(0x4201, 0x7F);
        assert_eq!(read(&mut console, 0x4017), [PADS[1], 0]);
        assert_eq!(read(&mut console, 0x4016), [PADS[0], 0]);
        console.write_bus(0x4200, 1);
        console.bus.io.enter_vblank();
        assert_eq!(console.read_bus(0x421F), 0);
        // All buttons are out: a controller that is there goes on with ones.
        assert_eq!(read(&mut console, 0x4016), [0xFFFF, 0]);
        assert_eq!(read(&mut console, 0x4017), [0xFFFF, 0]);
    }
}
