//! The bus for controllers and memory cards.

use nostyra_core_kit::state_fields;

use crate::memory::Memory;

/// What the controller in a port is doing. Buttons are 0 when pressed.
#[derive(Clone, Copy)]
pub struct Pad {
    pub is_connected: bool,
    pub buttons: u16,
    pub right_trigger: u8,
    pub left_trigger: u8,
    pub stick: [u8; 2],
}
state_fields!(Pad: is_connected, buttons, right_trigger, left_trigger, stick);

pub struct Maple {
    pub pads: [Pad; 4],
}
state_fields!(Maple: pads);

mod command {
    pub const WHO: u8 = 1;
    pub const WHO_IN_DETAIL: u8 = 2;
    pub const STATUS: u8 = 9;
}

mod answer {
    pub const DEVICE: u8 = 5;
    pub const DEVICE_IN_DETAIL: u8 = 6;
    pub const DATA: u8 = 8;
    pub const UNKNOWN_COMMAND: u8 = 0xFD;
}

const CONTROLLER: u32 = 1;
/// The usual controller has these buttons, two triggers and a stick.
const ABILITIES: u32 = 0x000F_06FE;

impl Maple {
    pub fn new() -> Self {
        let pad = Pad {
            is_connected: false,
            buttons: 0xFFFF,
            right_trigger: 0,
            left_trigger: 0,
            stick: [0x80; 2],
        };
        let mut pads = [pad; 4];
        pads[0].is_connected = true;
        Self { pads }
    }

    /// Goes through a list of questions in memory. Says whether decoded code has changed, and
    /// how many bytes went over the bus.
    pub fn transfer(&self, memory: &mut Memory<'_>, table: u32) -> (bool, u32) {
        let mut at = table & 0x1FFF_FFE0;
        let mut has_changed = false;
        let mut bytes = 0;
        // No list is that long.
        for _ in 0..1024 {
            let head = memory.read32(at);
            // Only this pattern asks a question; the others do nothing.
            if head >> 8 & 7 == 0 {
                let target = memory.read32(at + 4);
                let words = (head & 0xFF) + 1;
                let answer = self.answer(memory, head >> 16 & 3, at + 8);
                for (i, word) in answer.iter().enumerate() {
                    has_changed |= memory.write32(target.wrapping_add(i as u32 * 4), *word);
                }
                bytes += (words + answer.len() as u32) * 4;
                at += 8 + words * 4;
            } else {
                at += 4;
            }
            if head >> 31 != 0 {
                break;
            }
        }
        (has_changed, bytes)
    }

    fn answer(&self, memory: &Memory<'_>, port: u32, question: u32) -> Vec<u32> {
        let head = memory.read32(question);
        let [command, to, from, _] = head.to_le_bytes();
        let pad = &self.pads[port as usize & 3];
        let is_controller = to & 0x3F == 0x20 || to & 0x3F == 0;
        if !pad.is_connected || !is_controller {
            return vec![u32::MAX];
        }
        let reply = |code: u8, data: &[u32]| {
            let head = u32::from_le_bytes([code, from, to | 0x20, data.len() as u8]);
            let mut words = vec![head];
            words.extend(data);
            words
        };
        match command {
            command::WHO => reply(answer::DEVICE, &identity()),
            command::WHO_IN_DETAIL => {
                let mut words = identity().to_vec();
                words.extend([0x2020_2020; 20]);
                reply(answer::DEVICE_IN_DETAIL, &words)
            }
            command::STATUS => reply(
                answer::DATA,
                &[
                    CONTROLLER.swap_bytes(),
                    u32::from_le_bytes([
                        pad.buttons as u8,
                        (pad.buttons >> 8) as u8,
                        pad.right_trigger,
                        pad.left_trigger,
                    ]),
                    u32::from_le_bytes([pad.stick[0], pad.stick[1], 0x80, 0x80]),
                ],
            ),
            _ => reply(answer::UNKNOWN_COMMAND, &[]),
        }
    }
}

/// What a controller says about itself.
fn identity() -> [u32; 28] {
    let mut bytes = [0; 112];
    bytes[..4].copy_from_slice(&CONTROLLER.to_be_bytes());
    bytes[4..8].copy_from_slice(&ABILITIES.to_be_bytes());
    // For all areas, plugged in at the top.
    bytes[16] = 0xFF;
    let mut text = |at: usize, size: usize, text: &str| {
        let field = &mut bytes[at..at + size];
        field.fill(b' ');
        field[..text.len()].copy_from_slice(text.as_bytes());
    };
    text(18, 30, "Dreamcast Controller");
    text(48, 60, "Nostyra");
    // Milliwatts, at rest and at most.
    bytes[108..].copy_from_slice(&[0xAE, 0x01, 0xF4, 0x01]);
    std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k])))
}
