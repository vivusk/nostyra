//! What is plugged into the controllers: a memory for saves, and a motor.
//!
//! The memory of a Controller Pak and the registers of a Rumble Pak are at different
//! addresses, so the first controller has both at once and nobody has to swap them in the
//! middle of a game. The other three have the motor only.
//!
//! Some games look for the memory first, and if they find it, no longer for a motor. Whether
//! they mean to save there cannot be seen: with a memory, Conker's Bad Fur Day, which never
//! does, reads the same places in the same order as Mario Kart 64, which does. Only without
//! one they differ, and then it is too late for the one that wanted to save. So a game keeps
//! the memory, even if that costs it the motor, unless it is known not to save there. For all
//! others the player can choose.

use nostyra_core_kit::state_fields;

use crate::saves::{Saves, PAK};

/// Games that save on the cartridge only and look for a memory first, by the two letters in the
/// middle of their code: GoldenEye, Conker. Whoever adds one has to have tried it: a game that
/// is here by mistake cannot save on a Controller Pak.
const MOTOR_ONLY: [[u8; 2]; 2] = [*b"GE", *b"FU"];

/// What is plugged into the first controller.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Plugged {
    #[default]
    Both,
    Memory,
    Motor,
}

impl Plugged {
    pub fn for_game(code: [u8; 2]) -> Self {
        if MOTOR_ONLY.contains(&code) {
            Self::Motor
        } else {
            Self::Both
        }
    }
}

/// Unlocks the motor when written, and says so when read.
const UNLOCKED: u8 = 0x80;

#[derive(Default)]
pub struct Paks {
    pub first: Plugged,
    unlocked: [bool; 4],
    turning: [bool; 4],
}

impl Paks {
    pub fn is_turning(&self, port: usize) -> bool {
        // A state may come from a player who had something else in there.
        self.turning[port] && self.has_motor(port)
    }

    fn has_memory(&self, port: usize) -> bool {
        port == 0 && self.first != Plugged::Motor
    }

    fn has_motor(&self, port: usize) -> bool {
        port != 0 || self.first != Plugged::Memory
    }

    /// 32 bytes; 0 where nothing is.
    pub fn read(&self, port: usize, at: usize, saves: &mut Saves) -> [u8; 32] {
        let mut data = [0; 32];
        if at < PAK {
            if self.has_memory(port) {
                data.copy_from_slice(saves.pak(port, at));
            }
        } else if self.has_motor(port) {
            data.fill(if at < 0xC000 {
                if self.unlocked[port] {
                    UNLOCKED
                } else {
                    0
                }
            } else {
                u8::from(self.turning[port])
            });
        }
        data
    }

    pub fn write(&mut self, port: usize, at: usize, data: &[u8], saves: &mut Saves) {
        if at < PAK {
            if self.has_memory(port) {
                saves.pak(port, at).copy_from_slice(data);
            }
        } else if self.has_motor(port) {
            // The last of the bytes is what stays.
            let value = data[31];
            if at < 0xC000 {
                // Small numbers choose a bank of a memory, which must not lock the motor.
                if value >= UNLOCKED || !self.has_memory(port) {
                    self.unlocked[port] = value == UNLOCKED;
                }
            } else {
                self.turning[port] = self.unlocked[port] && value & 1 != 0;
            }
        }
    }
}

state_fields!(Paks: unlocked, turning);
