//! The bus for controllers, memory cards and vibration packs.

use nostyra_core_kit::state_fields;

use crate::memory::Memory;
use crate::vibration::{self, Motor};
use crate::vmu::{date, function, Card};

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
    /// In the first and the second slot of each controller. They come and go with it.
    pub cards: [Card; 4],
    pub motors: [Motor; 4],
}
state_fields!(Maple: pads, cards, motors);

/// When a question is asked.
#[derive(Clone, Copy)]
pub struct Moment {
    pub clock: u64,
    /// Seconds of the console's calendar.
    pub calendar: u32,
}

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
    pub const ASK_AGAIN: u8 = 0xFC;
    pub const UNKNOWN_COMMAND: u8 = 0xFD;
    pub const UNKNOWN_FUNCTION: u8 = 0xFE;
}

const CONTROLLER: u32 = 1;
/// The usual controller has these buttons, two triggers and a stick.
const ABILITIES: u32 = 0x000F_06FE;
/// What the card can do, the highest bit first: buttons and an alarm; a screen of 48 by 32
/// dots; blocks of 512 bytes, written in four parts and read in one.
const CARD_ABILITIES: [u32; 3] = [0x7E7E_3F40, 0x0005_1000, 0x000F_4100];
/// Who is meant, or answers: the controller, or what is in its slots.
const PAD: u8 = 0x20;
const FIRST_SLOT: u8 = 1;
const SECOND_SLOT: u8 = 2;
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
            cards: std::array::from_fn(|_| Card::new()),
            motors: std::array::from_fn(|_| Motor::new()),
        }
    }

    /// Goes through a list of questions in memory. Says whether decoded code has changed, and
    /// how many bytes went over the bus.
    pub fn transfer(&mut self, memory: &mut Memory<'_>, table: u32, now: Moment) -> (bool, u32) {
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
                let answer = self.answer(memory, head >> 16 & 3, at + 8, now);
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

    fn answer(&mut self, memory: &Memory<'_>, port: u32, question: u32, now: Moment) -> Vec<u32> {
        let head = memory.read32(question);
        let [command, to, from, length] = head.to_le_bytes();
        let port = port as usize & 3;
        // The controller adds what is plugged into it.
        let own = match to & 0x3F {
            0 | PAD => PAD | FIRST_SLOT | SECOND_SLOT,
            slot @ (FIRST_SLOT | SECOND_SLOT) => slot,
            _ => return vec![u32::MAX],
        };
        if !self.pads[port].is_connected {
            return vec![u32::MAX];
        }
        let length = usize::from(length).min(LONGEST);
        let words: Vec<u32> = (0..length)
            .map(|i| memory.read32(question.wrapping_add(4 + 4 * i as u32)))
            .collect();
        let (code, data) = match own {
            FIRST_SLOT => ask_card(&mut self.cards[port], command, &words, now),
            SECOND_SLOT => ask_motor(&mut self.motors[port], command, &words, now),
            _ => self.ask_pad(port, command),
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
}

fn ask_card(card: &mut Card, command: u8, words: &[u32], now: Moment) -> (u8, Vec<u32>) {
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
        (command::ABOUT_MEMORY, function::STORAGE) => reply(&[], data(&card.about())),
        // 48 by 32 dots, each a bit.
        (command::ABOUT_MEMORY, function::SCREEN) => reply(&[], vec![word(0x2F1F_1002)]),
        (command::READ, function::STORAGE) => match card.read(block) {
            Some(bytes) => reply(&[place], data(bytes)),
            None => done(answer::FILE_ERROR),
        },
        // The card always has the console's time.
        (command::READ, function::CLOCK) => reply(&[], data(&date(now.calendar))),
        (command::WRITE, function::STORAGE) => {
            let words = words.get(2..).unwrap_or_default();
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
            let is_done = card.write(block, part.into(), &bytes);
            done(if is_done {
                answer::DONE
            } else {
                answer::FILE_ERROR
            })
        }
        (command::LAST_ERROR, function::STORAGE)
        | (command::WRITE | command::SET, function::SCREEN | function::CLOCK) => done(answer::DONE),
        (command::STATUS..=command::SET, _) => done(answer::UNKNOWN_FUNCTION),
        _ => done(answer::UNKNOWN_COMMAND),
    }
}

/// The pack's settings go by its one motor, which has number 1.
fn ask_motor(motor: &mut Motor, command: u8, words: &[u32], now: Moment) -> (u8, Vec<u32>) {
    let which = word(words.first().copied().unwrap_or(0));
    let place = words.get(1).copied().unwrap_or(0);
    let setting = words.get(2).copied().unwrap_or(0).to_le_bytes();
    let done = |is_done| {
        let code = if is_done {
            answer::DONE
        } else {
            answer::ASK_AGAIN
        };
        (code, Vec::new())
    };
    let reply = |more: &[u32]| {
        let mut words = vec![word(function::VIBRATION)];
        words.extend(more);
        (answer::DATA, words)
    };
    match (command, which) {
        (command::WHO | command::WHO_IN_DETAIL, _) => {
            let abilities = [vibration::ABILITIES, 0, 0];
            introduce(
                command,
                &identity(function::VIBRATION, abilities, &MOTOR_NAMES),
            )
        }
        (command::RESET | command::SLEEP, _) => {
            *motor = Motor::new();
            done(true)
        }
        (command::STATUS, function::VIBRATION) => reply(&[u32::from_le_bytes(motor.setting)]),
        (command::ABOUT_MEMORY, function::VIBRATION) if place as u8 == 1 => {
            reply(&[u32::from_le_bytes(vibration::MOTOR)])
        }
        (command::SET, function::VIBRATION) => done(motor.set(place.to_le_bytes(), now.clock)),
        // How long it goes on at most. Before that number, there is a bit for each motor.
        (command::READ, function::VIBRATION) if place == 0 => {
            reply(&[0, u32::from_le_bytes([0, 2, motor.longest, 0])])
        }
        (command::WRITE, function::VIBRATION) if place == 0 && words.len() > 2 => {
            if setting[1] & 2 != 0 {
                motor.longest = setting[2];
            }
            done(true)
        }
        (command::ABOUT_MEMORY | command::READ | command::WRITE, function::VIBRATION) => {
            done(false)
        }
        (command::STATUS..=command::SET, _) => (answer::UNKNOWN_FUNCTION, Vec::new()),
        _ => (answer::UNKNOWN_COMMAND, Vec::new()),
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

const MOTOR_NAMES: Names = Names {
    name: "Puru Puru Pack",
    power: [200, 1600],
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
        maple.transfer(&mut memory, 0x0C00_0000, NOW);
        let length = memory.read32(0x1000) >> 24;
        let count = if length == 0xFF { 1 } else { length + 1 };
        (0..count).map(|i| memory.read32(0x1000 + 4 * i)).collect()
    }

    fn block(number: u8, part: u8) -> u32 {
        u32::from_le_bytes([0, part, 0, number])
    }

    const STORAGE: u32 = word(function::STORAGE);
    const VIBRATION: u32 = word(function::VIBRATION);
    const NOW: Moment = Moment {
        clock: 1000,
        calendar: 0,
    };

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
        assert_eq!(maple.cards[0].data[17 * 512 + 128 + 4..][..4], [1, 1, 0, 0]);
    }

    #[test]
    fn wrong_questions_change_nothing() {
        let mut maple = Maple::new();
        let before = maple.cards[0].data.clone();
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
        assert!(maple.cards[0].data == before);
    }

    #[test]
    fn every_controller_has_a_card_and_a_motor_of_its_own() {
        let mut maple = Maple::new();
        maple.pads[1].is_connected = true;
        let who = |maple: &mut Maple, port, to| ask(maple, port, to, command::WHO, &[])[0];
        for port in 0..2 {
            assert_eq!(who(&mut maple, port, 0x20) >> 16 & 0xFF, 0x23);
            assert_eq!(who(&mut maple, port, 1) as u8, answer::DEVICE);
            assert_eq!(who(&mut maple, port, 2) as u8, answer::DEVICE);
            assert_eq!(who(&mut maple, port, 4), u32::MAX);
        }
        assert_eq!(who(&mut maple, 2, 0x20), u32::MAX);
        let mut words = vec![STORAGE, block(3, 0)];
        words.extend([7; 32]);
        ask(&mut maple, 1, 1, command::WRITE, &words);
        assert_eq!(maple.cards[1].data[3 * 512], 7);
        assert_eq!(maple.cards[0].data[3 * 512], 0);
        maple.pads[0].is_connected = false;
        assert_eq!(who(&mut maple, 0, 1), u32::MAX);
        assert_eq!(who(&mut maple, 0, 2), u32::MAX);
    }

    #[test]
    fn the_motor_is_set_and_tells_about_itself() {
        let mut maple = Maple::new();
        let mut ask = |command, words: &[u32]| ask(&mut maple, 0, 2, command, words);
        let bytes = u32::from_le_bytes;
        let about = ask(command::ABOUT_MEMORY, &[VIBRATION, 1]);
        assert_eq!(about[1..], [VIBRATION, bytes([0x10, 0xE0, 7, 0x3B])]);
        assert_eq!(ask(command::ABOUT_MEMORY, &[VIBRATION, 2])[0] as u8, 0xFC);
        // Two seconds at most, for the first motor only.
        for (setting, longest) in [([0, 2, 7, 0], 7), ([0, 4, 9, 0], 7)] {
            let answer = ask(command::WRITE, &[VIBRATION, 0, bytes(setting)]);
            assert_eq!(answer[0] as u8, answer::DONE);
            let answer = ask(command::READ, &[VIBRATION, 0]);
            assert_eq!(answer[1..], [VIBRATION, 0, bytes([0, 2, longest, 0])]);
        }
        let setting = bytes([0x11, 0x70, 0x20, 0]);
        assert_eq!(
            ask(command::SET, &[VIBRATION, setting])[0] as u8,
            answer::DONE
        );
        assert_eq!(ask(command::SET, &[VIBRATION, 0])[0] as u8, 0xFC);
        assert_eq!(
            ask(command::STATUS, &[VIBRATION])[1..],
            [VIBRATION, setting]
        );
        assert_eq!(
            ask(command::STATUS, &[STORAGE])[0] as u8,
            answer::UNKNOWN_FUNCTION
        );
        assert_eq!(maple.motors[0].strength(NOW.clock + 1), 7);
        assert_eq!(
            maple.motors[0].strength(NOW.clock + 2 * crate::bus::CLOCK),
            0
        );
    }

    #[test]
    fn the_card_has_the_time_of_the_console() {
        let answer = ask(
            &mut Maple::new(),
            0,
            1,
            command::READ,
            &[word(function::CLOCK), 0],
        );
        assert_eq!(answer[2].to_le_bytes(), [0x9E, 7, 1, 1]);
    }
}
