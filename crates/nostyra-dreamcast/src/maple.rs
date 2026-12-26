//! The bus for controllers and memory cards.

use nostyra_core_kit::state_fields;

use crate::memory::Memory;
use crate::vmu::{function, Card};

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
    /// In the first controller. It comes and goes with it.
    pub card: Card,
}
state_fields!(Maple: pads, card);

mod command {
    pub const WHO: u8 = 1;
    pub const WHO_IN_DETAIL: u8 = 2;
    pub const RESET: u8 = 3;
    pub const SLEEP: u8 = 4;
    pub const STATUS: u8 = 9;
    pub const ABOUT_MEMORY: u8 = 10;
    pub const READ: u8 = 11;
    pub const WRITE: u8 = 12;
    pub const LAST_ERROR: u8 = 13;
    pub const SET: u8 = 14;
}

mod answer {
    pub const DEVICE: u8 = 5;
    pub const DEVICE_IN_DETAIL: u8 = 6;
    pub const DONE: u8 = 7;
    pub const DATA: u8 = 8;
    pub const FILE_ERROR: u8 = 0xFB;
    pub const UNKNOWN_COMMAND: u8 = 0xFD;
    pub const UNKNOWN_FUNCTION: u8 = 0xFE;
}

const CONTROLLER: u32 = 1;
/// The usual controller has these buttons, two triggers and a stick.
const ABILITIES: u32 = 0x000F_06FE;
/// What the card can do, the highest bit first: buttons and an alarm; a screen of 48 by 32
/// dots; blocks of 512 bytes, written in four parts and read in one.
const CARD_ABILITIES: [u32; 3] = [0x7E7E_3F40, 0x0005_1000, 0x000F_4100];
/// Who is meant, or answers: the controller, or what is in its first slot.
const PAD: u8 = 0x20;
const FIRST_SLOT: u8 = 1;
/// The longest question is a whole picture for the screen.
const LONGEST: usize = 64;

/// Words on the bus have their highest byte first, but for the first one.
const fn word(value: u32) -> u32 {
    value.swap_bytes()
}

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
        Self {
            pads,
            card: Card::new(),
        }
    }

    /// Goes through a list of questions in memory. Says whether decoded code has changed, and
    /// how many bytes went over the bus.
    pub fn transfer(&mut self, memory: &mut Memory<'_>, table: u32) -> (bool, u32) {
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

    fn answer(&mut self, memory: &Memory<'_>, port: u32, question: u32) -> Vec<u32> {
        let head = memory.read32(question);
        let [command, to, from, length] = head.to_le_bytes();
        let port = port as usize & 3;
        let has_card = port == 0;
        // The device adds what is plugged into it.
        let (is_card, own) = match to & 0x3F {
            0 | PAD => (false, PAD | if has_card { FIRST_SLOT } else { 0 }),
            FIRST_SLOT if has_card => (true, FIRST_SLOT),
            _ => return vec![u32::MAX],
        };
        if !self.pads[port].is_connected {
            return vec![u32::MAX];
        }
        let length = usize::from(length).min(LONGEST);
        let words: Vec<u32> = (0..length)
            .map(|i| memory.read32(question.wrapping_add(4 + 4 * i as u32)))
            .collect();
        let (code, data) = if is_card {
            self.ask_card(command, &words)
        } else {
            self.ask_pad(port, command)
        };
        let address = to & 0xC0 | own;
        let head = u32::from_le_bytes([code, from, address, data.len() as u8]);
        let mut words = vec![head];
        words.extend(data);
        words
    }

    fn ask_pad(&self, port: usize, command: u8) -> (u8, Vec<u32>) {
        let pad = &self.pads[port];
        match command {
            command::WHO | command::WHO_IN_DETAIL => introduce(
                command,
                &identity(CONTROLLER, [ABILITIES, 0, 0], &PAD_NAMES),
            ),
            command::RESET | command::SLEEP => (answer::DONE, Vec::new()),
            command::STATUS => {
                let [low, high] = pad.buttons.to_le_bytes();
                let data = vec![
                    word(CONTROLLER),
                    u32::from_le_bytes([low, high, pad.right_trigger, pad.left_trigger]),
                    u32::from_le_bytes([pad.stick[0], pad.stick[1], 0x80, 0x80]),
                ];
                (answer::DATA, data)
            }
            _ => (answer::UNKNOWN_COMMAND, Vec::new()),
        }
    }

    fn ask_card(&mut self, command: u8, words: &[u32]) -> (u8, Vec<u32>) {
        let which = word(words.first().copied().unwrap_or(0));
        let place = words.get(1).copied().unwrap_or(0);
        let [_, part, high, low] = place.to_le_bytes();
        let block = usize::from(u16::from_be_bytes([high, low]));
        let done = |code: u8| (code, Vec::new());
        let data = |bytes: &[u8]| {
            let words = bytes.as_chunks::<4>().0.iter();
            words.map(|bytes| u32::from_le_bytes(*bytes)).collect()
        };
        let reply = |more: &[u32], bytes: Vec<u32>| {
            let mut words = vec![word(which)];
            words.extend(more);
            words.extend(bytes);
            (answer::DATA, words)
        };
        match (command, which) {
            (command::WHO | command::WHO_IN_DETAIL, _) => {
                let all = function::STORAGE | function::SCREEN | function::CLOCK;
                introduce(command, &identity(all, CARD_ABILITIES, &CARD_NAMES))
            }
            (command::RESET | command::SLEEP, _) => done(answer::DONE),
            // Its buttons, none of them pressed.
            (command::STATUS, function::CLOCK) => reply(&[], vec![0xFF]),
            (command::ABOUT_MEMORY, function::STORAGE) => reply(&[], data(&self.card.about())),
            // 48 by 32 dots, each a bit.
            (command::ABOUT_MEMORY, function::SCREEN) => reply(&[], vec![word(0x2F1F_1002)]),
            (command::READ, function::STORAGE) => match self.card.read(block) {
                Some(bytes) => reply(&[place], data(bytes)),
                None => done(answer::FILE_ERROR),
            },
            // The time on the card, which nobody has set.
            (command::READ, function::CLOCK) => reply(&[], data(&[0xCF, 7, 1, 1, 0, 0, 0, 4])),
            (command::WRITE, function::STORAGE) => {
                let words = words.get(2..).unwrap_or_default();
                let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
                let is_done = self.card.write(block, part.into(), &bytes);
                done(if is_done {
                    answer::DONE
                } else {
                    answer::FILE_ERROR
                })
            }
            (command::LAST_ERROR, function::STORAGE)
            | (command::WRITE | command::SET, function::SCREEN | function::CLOCK) => {
                done(answer::DONE)
            }
            (command::STATUS..=command::SET, _) => done(answer::UNKNOWN_FUNCTION),
            _ => done(answer::UNKNOWN_COMMAND),
        }
    }
}

struct Names {
    name: &'static str,
    /// Milliwatts, at rest and at most, in tenths.
    power: [u16; 2],
}

const PAD_NAMES: Names = Names {
    name: "Dreamcast Controller",
    power: [430, 500],
};
const CARD_NAMES: Names = Names {
    name: "Visual Memory",
    power: [124, 130],
};

fn introduce(command: u8, identity: &[u32; 28]) -> (u8, Vec<u32>) {
    let mut words = identity.to_vec();
    if command == command::WHO {
        return (answer::DEVICE, words);
    }
    words.extend([0x2020_2020; 20]);
    (answer::DEVICE_IN_DETAIL, words)
}

/// What a device says about itself.
fn identity(functions: u32, abilities: [u32; 3], names: &Names) -> [u32; 28] {
    let mut bytes = [0; 112];
    bytes[..4].copy_from_slice(&functions.to_be_bytes());
    for (i, ability) in abilities.into_iter().enumerate() {
        bytes[4 + 4 * i..][..4].copy_from_slice(&ability.to_be_bytes());
    }
    // For all areas, plugged in at the top.
    bytes[16] = 0xFF;
    let mut text = |at: usize, size: usize, text: &str| {
        let field = &mut bytes[at..at + size];
        field.fill(b' ');
        field[..text.len()].copy_from_slice(text.as_bytes());
    };
    text(18, 30, names.name);
    text(48, 60, "Nostyra");
    let [rest, most] = names.power.map(u16::to_le_bytes);
    bytes[108..110].copy_from_slice(&rest);
    bytes[110..].copy_from_slice(&most);
    std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryBox;

    /// Asks one question and gives the first bytes of the answer.
    fn ask(maple: &mut Maple, port: u32, to: u8, command: u8, words: &[u32]) -> Vec<u32> {
        let mut memory = MemoryBox::new();
        let mut memory = memory.parts();
        let head = [command, to, 0, words.len() as u8];
        let question = [
            1 << 31 | port << 16 | words.len() as u32,
            0x0C00_1000,
            u32::from_le_bytes(head),
        ];
        for (i, word) in question.iter().chain(words).enumerate() {
            memory.write32(4 * i as u32, *word);
        }
        maple.transfer(&mut memory, 0x0C00_0000);
        let length = memory.read32(0x1000) >> 24;
        let count = if length == 0xFF { 1 } else { length + 1 };
        (0..count).map(|i| memory.read32(0x1000 + 4 * i)).collect()
    }

    fn block(number: u8, part: u8) -> u32 {
        u32::from_le_bytes([0, part, 0, number])
    }

    const STORAGE: u32 = word(function::STORAGE);

    #[test]
    fn blocks_of_the_card_are_written_in_parts_and_read_whole() {
        let mut maple = Maple::new();
        for part in 0..4 {
            let mut words = vec![STORAGE, block(17, part)];
            words.extend((0..32).map(|i| u32::from(part) << 8 | i));
            let answer = ask(&mut maple, 0, 1, command::WRITE, &words);
            assert_eq!(answer, [u32::from_le_bytes([answer::DONE, 0, 1, 0])]);
        }
        let answer = ask(&mut maple, 0, 1, command::READ, &[STORAGE, block(17, 0)]);
        assert_eq!(answer[..3], [130 << 24 | 0x1_0008, STORAGE, block(17, 0)]);
        assert!((0..128).all(|i| answer[3 + i as usize] == ((i / 32) << 8 | (i % 32))));
        assert_eq!(maple.card.data[17 * 512 + 128 + 4..][..4], [1, 1, 0, 0]);
    }

    #[test]
    fn wrong_questions_change_nothing() {
        let mut maple = Maple::new();
        let before = maple.card.data.clone();
        let mut words = vec![STORAGE, block(17, 4)];
        words.extend([7; 32]);
        let code = |answer: Vec<u32>| answer[0] as u8;
        assert_eq!(
            code(ask(&mut maple, 0, 1, command::WRITE, &words)),
            answer::FILE_ERROR
        );
        // Too short, a block that is not there, and none at all.
        words[1] = block(17, 0);
        words.pop();
        assert_eq!(
            code(ask(&mut maple, 0, 1, command::WRITE, &words)),
            answer::FILE_ERROR
        );
        let far = u32::from_le_bytes([0, 0, 1, 0]);
        assert_eq!(
            code(ask(&mut maple, 0, 1, command::READ, &[STORAGE, far])),
            answer::FILE_ERROR
        );
        assert_eq!(
            code(ask(&mut maple, 0, 1, command::WRITE, &[])),
            answer::UNKNOWN_FUNCTION
        );
        assert_eq!(
            code(ask(&mut maple, 0, 1, 99, &[STORAGE])),
            answer::UNKNOWN_COMMAND
        );
        assert!(maple.card.data == before);
    }

    #[test]
    fn only_the_first_controller_has_a_card() {
        let mut maple = Maple::new();
        maple.pads[1].is_connected = true;
        let who = |maple: &mut Maple, port, to| ask(maple, port, to, command::WHO, &[])[0];
        assert_eq!(who(&mut maple, 0, 0x20) >> 16 & 0xFF, 0x21);
        assert_eq!(who(&mut maple, 0, 1) as u8, answer::DEVICE);
        assert_eq!(who(&mut maple, 1, 0x20) >> 16 & 0xFF, 0x20);
        assert_eq!(who(&mut maple, 1, 1), u32::MAX);
        assert_eq!(who(&mut maple, 2, 0x20), u32::MAX);
        maple.pads[0].is_connected = false;
        assert_eq!(who(&mut maple, 0, 1), u32::MAX);
    }
}
