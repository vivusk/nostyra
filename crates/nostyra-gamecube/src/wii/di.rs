//! `/dev/di`, the disc drive. After WiiBrew, "/dev/di".

use super::ios::{word, Call, Ios};
use super::ipc::TO_ANSWER;
use super::partition::Chosen;
use crate::console::Console;

const DONE: i32 = 1;
const TROUBLE: i32 = 2;
const COVER_CLOSED: i32 = 4;
const FORBIDDEN: i32 = 0x20;
const WRONG: i32 = 0x80;

/// What the drive says went wrong: nothing like that on this disc, no such place, and no such
/// speed.
const NO_COMMAND: u32 = 0x0005_2000;
const NO_PLACE: u32 = 0x0005_2100;
const NO_SPEED: u32 = 0x0005_2400;

/// Bytes the drive delivers in a second, and into how many parts of a second a look for
/// the place fits. In the middle of a disc; the real one is slower inside and quicker outside.
const SPEED: u64 = 8_000_000;
const LOOKS: u64 = 1000;

#[derive(Default)]
pub struct Drive {
    pub chosen: Chosen,
    pub trouble: u32,
}

impl Ios {
    pub fn drive(&mut self, console: &mut Console, call: &Call) -> (i32, u64) {
        let command = console.bytes(call.given(0));
        let (a, b) = (word(&command, 4), word(&command, 8));
        let mut cycles = TO_ANSWER;
        let result = match call.number {
            0x12 => {
                let mut answer = [0; 0x20];
                answer[4..8].copy_from_slice(&0x2006_0526u32.to_be_bytes());
                console.give(call.wanted(0), &answer);
                DONE
            }
            // The disc's name.
            0x70 => self.read_disc(console, call, 0, 0x20),
            0x71 => {
                let hz = console.hw.model.hz();
                cycles += u64::from(a) * hz / SPEED + hz / LOOKS;
                self.read_partition(console, call, u64::from(b) << 2, a)
            }
            0x79 => COVER_CLOSED,
            0x7A => {
                console.give_words(call.wanted(0), &[0]);
                DONE
            }
            0x88 => {
                let there = if console.disc.is_some() { 2 } else { 1 };
                console.give_words(call.wanted(0), &[there]);
                DONE
            }
            // Resets, and interrupts of the cover.
            0x7E | 0x85..=0x87 | 0x89 | 0x8A => DONE,
            0x8B => self.open_partition(console, call, u64::from(a) << 2),
            0x8C => {
                self.drive.chosen = Chosen::default();
                DONE
            }
            // Only what is in front of the partitions, and two places behind the end of a
            // disc with one layer or two: games look whether that is an error.
            0x8D => match (b, a) {
                (0..0x1_4000, 0..=0x5_0000) if b + a.div_ceil(4) <= 0x1_4000 => {
                    self.read_disc(console, call, u64::from(b) << 2, a)
                }
                (0x460A_0000 | 0x7ED4_0000, 0..=0x20) => {
                    self.drive.trouble = NO_PLACE;
                    TROUBLE
                }
                _ => FORBIDDEN,
            },
            // The end of the ring inside a disc's first track, which no image has: nothing,
            // then a one that games look for, and twelve bytes that differ from disc to disc.
            0xDA => {
                let mut ring = [0; 0x40];
                ring[0x33] = 1;
                console.give(call.wanted(0), &ring);
                DONE
            }
            0x95 | 0x96 | 0xD2 | 0xD9 | 0xDB | 0xDC => {
                console.give_words(call.wanted(0), &[0]);
                DONE
            }
            // How quickly the disc may turn; the highest speed is refused.
            0xDD if a & 3 == 3 => {
                self.drive.trouble = NO_SPEED;
                TROUBLE
            }
            0xAB | 0xDD | 0xE1..=0xE4 => DONE,
            // Questions for films: keys, and who may see them. Games check that the drive
            // refuses them for their discs, as it does.
            0xA4 => {
                self.drive.trouble = NO_COMMAND;
                TROUBLE
            }
            0xE0 => {
                let trouble = std::mem::take(&mut self.drive.trouble);
                console.give_words(call.wanted(0), &[trouble]);
                DONE
            }
            other => {
                console.note(|| format!("drive question {other:X}"));
                WRONG
            }
        };
        (result, cycles)
    }

    /// Reads the disc as it is, without partitions.
    fn read_disc(&mut self, console: &mut Console, call: &Call, at: u64, bytes: u32) -> i32 {
        let Some(mut data) = console.room(call.wanted(0), bytes) else {
            return WRONG;
        };
        let read = console.disc.as_mut().map(|disc| disc.read(at, &mut data));
        if !matches!(read, Some(Ok(()))) {
            self.drive.trouble = NO_PLACE;
            return TROUBLE;
        }
        console.give(call.wanted(0), &data);
        DONE
    }

    fn read_partition(&mut self, console: &mut Console, call: &Call, at: u64, bytes: u32) -> i32 {
        let chosen = self.drive.chosen;
        let partition = self.partitions.get(chosen.number as usize);
        let Some(partition) = partition.filter(|_| chosen.there) else {
            self.drive.trouble = NO_COMMAND;
            return TROUBLE;
        };
        let Some(mut data) = console.room(call.wanted(0), bytes) else {
            return WRONG;
        };
        let read = match &mut console.disc {
            Some(disc) => partition.read(disc, at, &mut data),
            None => Err("no disc".into()),
        };
        if let Err(error) = read {
            console.note(|| format!("disc at {at:X}, {bytes:X} bytes: {error}"));
            self.drive.trouble = NO_PLACE;
            return TROUBLE;
        }
        console.give(call.wanted(0), &data);
        DONE
    }

    fn open_partition(&mut self, console: &mut Console, call: &Call, at: u64) -> i32 {
        let number = self.partitions.iter().position(|p| p.at == at);
        let Some(number) = number else {
            self.drive.trouble = NO_PLACE;
            return TROUBLE;
        };
        self.drive.chosen = Chosen {
            there: true,
            number: number as u32,
        };
        console.give(call.wanted(0), &self.partitions[number].tmd);
        console.give_words(call.wanted(1), &[0]);
        DONE
    }
}
