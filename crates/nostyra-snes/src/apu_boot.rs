//! The SPC700's power-on program upload, as behaviour instead of a ROM dump.
//!
//! Real units run a 64-byte Nintendo boot ROM. Nostyra ships no console firmware, so this
//! implements the documented handshake: announce $AA/$BB, wait for $CC, then receive
//! blocks through the four ports until the CPU sends a start address.

use crate::apu::Apu;

/// Address of the boot program; jumping here restarts the upload.
pub const BOOT_ENTRY: u16 = 0xFFC0;
/// SPC700 cycles charged per handshake step: one polling loop of the real program.
const STEP_CYCLES: u64 = 8;
/// Storing a byte and looping back; with the two steps before it, a round of the receive
/// loop takes the real 25 cycles.
const STORE_CYCLES: u64 = 9;
const CLEAR_CYCLES: u64 = 2400;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(u8)]
enum Stage {
    #[default]
    Off,
    Clear,
    WaitForStart,
    WaitForFirstByte,
    Receive,
}

#[derive(Clone, Default)]
pub struct BootLoader {
    stage: Stage,
    address: u16,
    index: u8,
    /// The counter port changed; the data ports are read one step later. A 16-bit CPU
    /// store reaches the counter port first, so reading at once would get stale data.
    seen: bool,
}

impl BootLoader {
    pub fn start() -> Self {
        Self {
            stage: Stage::Clear,
            ..Self::default()
        }
    }

    pub fn running(&self) -> bool {
        self.stage != Stage::Off
    }

    /// Compact form for save states.
    pub fn to_bytes(&self) -> [u8; 5] {
        let [low, high] = self.address.to_le_bytes();
        [self.stage as u8, low, high, self.index, u8::from(self.seen)]
    }

    pub fn from_bytes(bytes: [u8; 5]) -> Self {
        let stage = match bytes[0] {
            1 => Stage::Clear,
            2 => Stage::WaitForStart,
            3 => Stage::WaitForFirstByte,
            4 => Stage::Receive,
            _ => Stage::Off,
        };
        Self {
            stage,
            address: u16::from_le_bytes([bytes[1], bytes[2]]),
            index: bytes[3],
            seen: bytes[4] != 0,
        }
    }
}

impl Apu {
    pub(crate) fn run_boot_loader(&mut self) {
        self.cycles += STEP_CYCLES;
        let [kick, command, low, high] = self.inputs;
        let news = match self.boot.stage {
            Stage::Off | Stage::Clear => false,
            Stage::WaitForStart => kick == 0xCC,
            Stage::WaitForFirstByte => kick == 0,
            Stage::Receive => (self.boot.index.wrapping_sub(kick) as i8) <= 0,
        };
        if news && !std::mem::replace(&mut self.boot.seen, true) {
            return;
        }
        self.boot.seen = false;
        let progressed = match self.boot.stage {
            Stage::Off => true,
            Stage::Clear => {
                self.ram[..0xF0].fill(0);
                self.smp.sp = 0xEF;
                self.outputs[..2].copy_from_slice(&[0xAA, 0xBB]);
                self.cycles += CLEAR_CYCLES;
                self.boot.stage = Stage::WaitForStart;
                true
            }
            Stage::WaitForStart => {
                let started = kick == 0xCC;
                if started {
                    self.begin_block(kick, command, u16::from_le_bytes([low, high]));
                }
                started
            }
            Stage::WaitForFirstByte => {
                if kick == 0 {
                    self.boot.stage = Stage::Receive;
                }
                kick == 0
            }
            Stage::Receive => self.receive(kick, command, u16::from_le_bytes([low, high])),
        };
        if !progressed {
            // Ports cannot change before the CPU runs again.
            self.cycles = self.cycles.max(self.target);
        }
    }

    fn receive(&mut self, kick: u8, value: u8, address: u16) -> bool {
        let index = self.boot.index;
        if kick == index {
            self.outputs[0] = index;
            let at = self.boot.address.wrapping_add(u16::from(index));
            self.write(at, value);
            self.cycles += STORE_CYCLES;
            self.boot.index = index.wrapping_add(1);
            if self.boot.index == 0 {
                self.boot.address = self.boot.address.wrapping_add(0x100);
            }
            return true;
        }
        // A counter ahead of the expected one ends the block.
        let ended = (index.wrapping_sub(kick) as i8) < 0;
        if ended {
            self.begin_block(kick, value, address);
        }
        ended
    }

    /// A zero command means "run the program at `address`".
    fn begin_block(&mut self, kick: u8, command: u8, address: u16) {
        self.outputs[0] = kick;
        self.ram[0..2].copy_from_slice(&address.to_le_bytes());
        if command != 0 {
            self.boot = BootLoader {
                stage: Stage::WaitForFirstByte,
                address,
                ..BootLoader::default()
            };
        } else {
            self.boot.stage = Stage::Off;
            (self.smp.a, self.smp.x, self.smp.y) = (0, 0, 0);
            self.smp.pc = address;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(apu: &mut Apu, ports: [u8; 4]) {
        // The counter port goes last, as real upload code does.
        for (port, value) in (0u8..4).zip(ports).rev() {
            apu.write_port(port, value);
        }
        apu.run_for(2000, false);
    }

    #[test]
    fn a_word_store_does_not_deliver_the_previous_byte() {
        let mut apu = Apu::new();
        apu.reset();
        apu.run_for(200_000, false);
        send(&mut apu, [0xCC, 1, 0x00, 0x02]);
        apu.write_port(0, 0);
        apu.run_for(60, false);
        apu.write_port(1, 0x77);
        apu.run_for(2000, false);
        assert_eq!(apu.ram[0x200], 0x77);
    }

    #[test]
    fn uploads_a_block_and_starts_the_program() {
        let mut apu = Apu::new();
        apu.reset();
        apu.run_for(200_000, false);
        assert_eq!(apu.outputs[..2], [0xAA, 0xBB]);
        send(&mut apu, [0xCC, 1, 0x00, 0x02]);
        assert_eq!(apu.read_port(0), 0xCC);
        // BRA to itself.
        send(&mut apu, [0, 0x2F, 0, 0]);
        assert_eq!(apu.read_port(0), 0);
        send(&mut apu, [1, 0xFE, 0, 0]);
        assert_eq!(apu.ram[0x200..0x202], [0x2F, 0xFE]);
        send(&mut apu, [3, 0, 0x00, 0x02]);
        assert!(!apu.boot.running());
        assert_eq!(apu.smp.pc, 0x200);
    }
}
