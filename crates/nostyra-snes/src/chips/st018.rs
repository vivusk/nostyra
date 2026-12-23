//! ST018 (Hayazashi Nidan Morita Shougi 2): an ARM processor that plays shogi, running the
//! program from the user's firmware file.
//!
//! The registers are not documented by the maker. No firmware was at hand to try this
//! with; only the processor itself is covered by tests.

use super::arm::{Arm, ArmBus};
use crate::state_codec::{StateCodec, StateItem};

const PROGRAM: usize = 0x2_0000;
const RAM: usize = 0x4000;

/// Status register bits.
const FOR_SNES: u8 = 0x01;
const SIGNAL: u8 = 0x04;
const FOR_ARM: u8 = 0x08;
const RUNNING: u8 = 0x80;

struct Parts {
    /// 128 KiB program, then 32 KiB data.
    firmware: Vec<u8>,
    ram: Box<[u8; RAM]>,
    status: u8,
    to_snes: u8,
    to_arm: u8,
}

pub struct St018 {
    arm: Arm,
    parts: Parts,
    budget: i32,
}

impl ArmBus for Parts {
    fn read(&mut self, address: u32, byte: bool) -> u32 {
        let (program, data) = self.firmware.split_at(PROGRAM);
        let memory = match address >> 28 {
            0x0 => program,
            0xA => data,
            0xE => &self.ram[..],
            0x4 => {
                return u32::from(match address & 0x3F {
                    0x10 => {
                        self.status &= !FOR_ARM;
                        self.to_arm
                    }
                    0x20 => self.status,
                    _ => 0,
                })
            }
            _ => return 0,
        };
        // All sizes are powers of two.
        let at = address as usize & (memory.len() - 1);
        if byte {
            return memory[at].into();
        }
        u32::from_le_bytes([memory[at], memory[at + 1], memory[at + 2], memory[at + 3]])
    }

    fn write(&mut self, address: u32, value: u32, byte: bool) {
        let at = address as usize & (RAM - 1);
        match address >> 28 {
            0xE if byte => self.ram[at] = value as u8,
            0xE => self.ram[at..at + 4].copy_from_slice(&value.to_le_bytes()),
            0x4 => match address & 0x3F {
                0x00 => {
                    self.to_snes = value as u8;
                    self.status |= FOR_SNES;
                }
                0x10 => self.status |= SIGNAL,
                _ => {}
            },
            _ => {}
        }
    }
}

impl St018 {
    pub fn new(firmware: &[u8]) -> Box<Self> {
        Box::new(Self {
            arm: Arm::default(),
            parts: Parts {
                firmware: firmware.to_vec(),
                ram: Box::new([0; RAM]),
                status: 0,
                to_snes: 0,
                to_arm: 0,
            },
            budget: 0,
        })
    }

    pub fn reset(&mut self) {
        self.arm.reset();
        (self.parts.status, self.budget) = (RUNNING, 0);
    }

    pub fn run_for(&mut self, clocks: i32) {
        if self.parts.status & RUNNING == 0 {
            return;
        }
        self.budget += clocks;
        while self.budget > 0 {
            self.budget -= self.arm.step(&mut self.parts);
        }
    }

    pub fn read(&mut self, register: u16) -> Option<u8> {
        Some(match register {
            0x3800 => {
                self.parts.status &= !FOR_SNES;
                self.parts.to_snes
            }
            0x3802 => {
                self.parts.status &= !SIGNAL;
                0
            }
            0x3804 => self.parts.status,
            _ => return None,
        })
    }

    pub fn write(&mut self, register: u16, value: u8) -> bool {
        match register {
            0x3802 => {
                self.parts.to_arm = value;
                self.parts.status |= FOR_ARM;
            }
            0x3804 if value & 1 != 0 => self.parts.status = 0,
            0x3804 if self.parts.status & RUNNING == 0 => self.reset(),
            0x3804 => {}
            _ => return false,
        }
        true
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        self.arm.sync(codec);
        codec.bytes(&mut self.parts.ram[..]);
        self.parts.status.sync(codec);
        self.parts.to_snes.sync(codec);
        self.parts.to_arm.sync(codec);
        self.budget.sync(codec);
        self.budget = self.budget.clamp(-64, 64);
    }
}
