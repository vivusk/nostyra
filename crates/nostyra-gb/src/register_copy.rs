//! A copy of the registers for frontends that look at memory from outside: achievements.
//!
//! Many registers are worked out when the program reads them, so there is no byte to show.
//! The copy holds what the program would read at the end of the last frame. It is not part
//! of save states, and making it leaves no trace in the machine.

use crate::bus::Bus;
use crate::console::Console;

/// 0xFF00 to 0xFF7F, and behind them the interrupt enable register at 0xFFFF.
pub type RegisterCopy = [u8; REGISTERS + 1];
pub const REGISTERS: usize = 0x80;

impl Console {
    /// Call when the machine is between two frames and sound has been played up to now.
    pub(crate) fn copy_registers(&mut self) {
        self.bus.copy_registers(&mut self.registers);
    }
}

impl Bus {
    fn copy_registers(&mut self, copy: &mut RegisterCopy) {
        let clock = self.clock;
        // Reading brings these up to date, which a state would show. What a read does to the
        // sound chip has been done: `Sound::finish` ran up to this moment.
        let timer = self.timer.clone();
        let serial = self.serial.clone();
        let position = self.ppu.position();
        let (irq_flags, next_event) = (self.irq_flags, self.next_event);
        let steady_until = self.steady_until;
        for register in (0..0x10).chain(0x40..REGISTERS) {
            copy[register] = self.read_io(register as u8, clock);
        }
        copy[0x10..0x40].copy_from_slice(&self.sound.read_all(clock));
        copy[REGISTERS] = self.irq_enable;
        (self.timer, self.serial) = (timer, serial);
        self.ppu.set_position(position);
        (self.irq_flags, self.next_event) = (irq_flags, next_event);
        self.steady_until = steady_until;
    }
}

#[cfg(test)]
#[path = "register_copy_tests.rs"]
mod tests;
