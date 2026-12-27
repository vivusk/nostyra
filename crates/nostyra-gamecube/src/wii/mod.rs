//! What the Wii has beside a quicker GameCube: the registers of its big chip, and the second
//! processor with its operating system, IOS. That one does not run here: programs only see its
//! answers, so this part gives them.
//!
//! After WiiBrew ("Hardware/IPC", "Hollywood/Registers", "IOS") and what games do with it.

mod boot;
pub use boot::start;
mod di;
mod es;
mod fs;
mod hands;
pub use hands::Grip;
mod ios;
mod ipc;
mod kd;
mod messages;
pub mod nand;
#[cfg(test)]
mod order_tests;
mod partition;
pub mod radio;
mod saves;
pub use saves::Saves;
mod settings;
mod state;
mod stm;

use nostyra_core_kit::Input;

use crate::console::Console;
use ipc::Mailbox;
pub use partition::{Kind, Partition};
use radio::remote::Held;

/// The registers: also at 0x0D80_0000, where only trusted programs may write on the real one.
const FLAGS: u32 = 0x30;
const MASK: u32 = 0x34;
const TIMER: u32 = 0x10;
const VERSION: u32 = 0x214;
/// The timer counts at 1.898 MHz.
const CYCLES_PER_COUNT: u64 = 384;
/// The interrupt of the mailbox.
const MAIL: u32 = 1 << 30;
const REGISTERS: usize = 0x400 / 4;

/// `RETRO_DEVICE_NONE`.
pub const NO_DEVICE: std::ffi::c_uint = 0;

pub struct Wii {
    registers: [u32; REGISTERS],
    mailbox: Mailbox,
    pub ios: ios::Ios,
    pub hands: [hands::Hand; radio::REMOTES],
}

impl Default for Wii {
    fn default() -> Self {
        let mut registers = [0; REGISTERS];
        // The chip of the consoles that were sold.
        registers[VERSION as usize / 4] = 0x11;
        Self {
            registers,
            mailbox: Mailbox::default(),
            ios: ios::Ios::default(),
            hands: hands::hands(),
        }
    }
}

impl Wii {
    /// An interrupt of the big chip waits and is let through.
    pub fn calls(&self) -> bool {
        self.registers[FLAGS as usize / 4] & self.registers[MASK as usize / 4] != 0
    }

    fn look_for_mail(&mut self) {
        if self.mailbox.calls() {
            self.registers[FLAGS as usize / 4] |= MAIL;
        }
    }
}

/// Whether an address is one of these registers.
fn register(at: u32) -> Option<u32> {
    let is_one = matches!(at >> 16, 0x0D00 | 0x0D80) && at & 0xFFFF < REGISTERS as u32 * 4;
    is_one.then_some(at & 0x3FC)
}

/// The devices that a GameCube has 16 MB lower.
fn moved_device(at: u32) -> Option<u32> {
    (at & 0xFFFF_F000 == 0x0D00_6000).then_some(at & 0x7FFF)
}

/// A stick this far from its middle is one that somebody moves.
const MOVED: u16 = 0x4000;

impl Console {
    /// One field with these controls. A player whose controller is not plugged in holds a
    /// remote without batteries.
    pub fn hold_remotes(&mut self, input: &Input, grip: Grip) {
        let Some(wii) = &mut self.wii else {
            return;
        };
        for (number, hand) in wii.hands.iter_mut().enumerate() {
            let is_there = input.devices[number] != NO_DEVICE && grip != Grip::Nothing;
            let held = is_there.then(|| hand.hold(number, input, grip));
            wii.ios.radio.hold(number, held);
            let is_moved = |by: &i16| by.unsigned_abs() > MOVED;
            if input.pads[number] != 0 || input.sticks[number].iter().any(is_moved) {
                wii.ios.radio.wake(number);
            }
        }
    }

    /// For measuring: how remote `number` is held, its buttons as in a report.
    pub fn hold_remote(&mut self, number: usize, buttons: u16, pointer: Option<[f32; 2]>) {
        if let Some(wii) = &mut self.wii {
            let held = Held {
                buttons,
                pointer,
                ..Held::default()
            };
            wii.ios.radio.hold(number, Some(held));
        }
    }

    /// Reads a word of what only the Wii has. `None` if there is nothing.
    pub fn wii_read32(&mut self, at: u32) -> Option<u32> {
        if let Some(at) = moved_device(at) {
            return self.wii.is_some().then(|| self.register_read32(at));
        }
        let time = self.now() / CYCLES_PER_COUNT;
        let wii = self.wii.as_mut()?;
        let register = register(at)?;
        Some(match register {
            0..0x10 => wii.mailbox.read(register),
            TIMER => time as u32,
            _ => wii.registers[register as usize / 4],
        })
    }

    pub fn wii_write32(&mut self, at: u32, value: u32) -> Option<()> {
        if let Some(at) = moved_device(at) {
            self.wii.as_ref()?;
            self.register_write32(at, value);
            return Some(());
        }
        let now = self.now();
        let wii = self.wii.as_mut()?;
        let register = register(at)?;
        match register {
            0..0x10 => {
                wii.mailbox.write(register, value, now);
                wii.look_for_mail();
                self.await_mail();
            }
            FLAGS => {
                wii.registers[register as usize / 4] &= !value;
                wii.look_for_mail();
            }
            VERSION | TIMER => {}
            _ => wii.registers[register as usize / 4] = value,
        }
        self.look_for_interrupts();
        Some(())
    }
}
