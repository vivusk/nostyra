//! A Wii Remote: buttons, how it is held, its memory and its lamps. After WiiBrew, "Wiimote".

use std::collections::VecDeque;

use super::camera;
pub use super::extension::Nunchuk;
use super::extension::Registers;

pub const NAME: &[u8] = b"Nintendo RVL-CNT-01";
/// A joystick of its own class, the low byte first.
pub const CLASS: [u8; 3] = [0x04, 0x25, 0x00];
/// Encryption, change of roles, hold, sniff.
pub const ABILITIES: [u8; 8] = [0xE4, 0, 0, 0, 0, 0, 0, 0];

/// Buttons, by their place in a report's first two bytes.
pub mod button {
    pub const LEFT: u16 = 0x0100;
    pub const RIGHT: u16 = 0x0200;
    pub const DOWN: u16 = 0x0400;
    pub const UP: u16 = 0x0800;
    pub const PLUS: u16 = 0x1000;
    pub const TWO: u16 = 0x0001;
    pub const ONE: u16 = 0x0002;
    pub const B: u16 = 0x0004;
    pub const A: u16 = 0x0008;
    pub const MINUS: u16 = 0x0010;
    pub const HOME: u16 = 0x0080;
    pub const ALL: u16 = 0x1F9F;
}

/// How somebody holds a remote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub buttons: u16,
    /// Where it points at the television, right and down from -1 to 1.
    pub pointer: Option<[f32; 2]>,
    /// In g: to the left, to the back, up. Lying still that is only up.
    pub acceleration: [f32; 3],
    pub nunchuk: Option<Nunchuk>,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            buttons: 0,
            pointer: None,
            acceleration: [0.0, 0.0, 1.0],
            nunchuk: None,
        }
    }
}

/// The measure of 0 g and 1 g, of ten bits.
const NO_GRAVITY: f32 = 512.0;
const ONE_GRAVITY: f32 = 104.0;

pub fn gravity(by: f32) -> u16 {
    (NO_GRAVITY + by * ONE_GRAVITY).clamp(0.0, 1023.0) as u16
}

/// Reports from the console.
const LAMPS: u8 = 0x11;
const HOW: u8 = 0x12;
const CAMERA: u8 = 0x13;
const SPEAKER: u8 = 0x14;
const ASK_STATE: u8 = 0x15;
const WRITE: u8 = 0x16;
const READ: u8 = 0x17;
const SOUND: u8 = 0x18;
const QUIET: u8 = 0x19;
const CAMERA_LOGIC: u8 = 0x1A;
/// Reports to the console.
const STATE: u8 = 0x20;
const MEMORY: u8 = 0x21;
const DONE: u8 = 0x22;

/// Mistakes with memory: nothing plugged in there, and no such place.
const NOTHING_THERE: u8 = 7;
const NO_PLACE: u8 = 8;

/// The part of the remote's memory that can be read.
const MEMORY_BYTES: usize = 0x1700;
const BATTERY: u8 = 0xC8;

pub struct Remote {
    pub held: Option<Held>,
    pub answers: VecDeque<Vec<u8>>,
    pub rumbles: bool,
    pub(in crate::wii) memory: Vec<u8>,
    pub(in crate::wii) speaker: [u8; 10],
    pub(in crate::wii) camera: [u8; 0x34],
    pub(in crate::wii) extension: Registers,
    pub(in crate::wii) lamps: u8,
    /// The camera and the speaker are on.
    pub(in crate::wii) sees: bool,
    pub(in crate::wii) speaks: bool,
    /// Which report the console wants, and whether also without news.
    pub(in crate::wii) kind: u8,
    pub(in crate::wii) always: bool,
    /// The console has to choose a report again after something was plugged in or out.
    pub(in crate::wii) silent: bool,
    pub(in crate::wii) plugged: bool,
    pub(in crate::wii) last: Vec<u8>,
    /// The second half of a picture in two reports is next.
    pub(in crate::wii) half: bool,
}

/// Each block of the memory ends with its sum and 0x55.
fn with_sum(block: &[u8]) -> Vec<u8> {
    let sum = block
        .iter()
        .fold(0x55u8, |sum, byte| sum.wrapping_add(*byte));
    let mut block = block.to_vec();
    block.push(sum);
    block
}

fn memory() -> Vec<u8> {
    let mut memory = vec![0; MEMORY_BYTES];
    // Where four points are that the camera was adjusted with.
    let points = [[0x80, 0x60], [0x380, 0x60], [0x380, 0x2A0], [0x80, 0x2A0]].map(Some);
    let camera = with_sum(&camera::basic(&points));
    let high = |by: f32| (gravity(by) >> 2) as u8;
    let (zero, one) = (high(0.0), high(1.0));
    let measures = with_sum(&[zero, zero, zero, 0, one, one, one, 0, 0x40]);
    let mut at = 0;
    for block in [&camera, &camera, &measures, &measures] {
        memory[at..at + block.len()].copy_from_slice(block);
        at += block.len();
    }
    memory
}

/// Whether an address of a register belongs to what is plugged in.
fn is_extension(at: u32) -> bool {
    at >> 16 & 0xFE == 0xA4
}

impl Remote {
    pub fn new(number: usize) -> Self {
        let mut remote = Self {
            held: (number == 0).then(Held::default),
            answers: VecDeque::new(),
            rumbles: false,
            memory: memory(),
            speaker: [0; 10],
            camera: [0; 0x34],
            extension: Registers::default(),
            lamps: 0,
            sees: false,
            speaks: false,
            kind: 0x30,
            always: false,
            silent: false,
            plugged: false,
            last: Vec::new(),
            half: false,
        };
        remote.start_over();
        remote
    }

    /// Disconnected: only the memory stays.
    pub fn start_over(&mut self) {
        self.answers.clear();
        self.rumbles = false;
        self.speaker = [0; 10];
        self.camera = [0; 0x34];
        self.extension = Registers::default();
        self.lamps = 0;
        (self.sees, self.speaks) = (false, false);
        self.kind = 0x30;
        (self.always, self.silent, self.half) = (false, false, false);
        self.plugged = self.held.is_some_and(|held| held.nunchuk.is_some());
        self.last.clear();
    }

    fn buttons(&self) -> [u8; 2] {
        let held = self.held.unwrap_or_default();
        (held.buttons & button::ALL).to_be_bytes()
    }

    /// A report from the console.
    pub fn order(&mut self, report: &[u8]) {
        let Some((&kind, given)) = report.split_first() else {
            return;
        };
        let first = given.first().copied().unwrap_or(0);
        self.rumbles = first & 1 != 0;
        let on = first & 4 != 0;
        match kind {
            LAMPS => self.lamps = first & 0xF0,
            HOW => {
                self.always = on;
                self.kind = given.get(1).copied().unwrap_or(0x30);
                self.silent = false;
                self.last.clear();
            }
            CAMERA => self.sees = on,
            SPEAKER => self.speaks = on,
            ASK_STATE => {
                self.tell_state();
                return;
            }
            WRITE => {
                let result = self.write(given);
                self.acknowledge(kind, result);
                return;
            }
            READ => {
                self.read(given);
                return;
            }
            // There is no speaker here.
            SOUND => return,
            QUIET | CAMERA_LOGIC => {}
            _ => return,
        }
        if first & 2 != 0 {
            self.acknowledge(kind, 0);
        }
    }

    fn acknowledge(&mut self, kind: u8, result: u8) {
        let [a, b] = self.buttons();
        self.answers.push_back(vec![DONE, a, b, kind, result]);
    }

    fn tell_state(&mut self) {
        let [a, b] = self.buttons();
        let flags = u8::from(self.plugged) << 1
            | u8::from(self.speaks) << 2
            | u8::from(self.sees) << 3
            | self.lamps;
        self.answers
            .push_back(vec![STATE, a, b, flags, 0, 0, BATTERY]);
    }

    /// The registers at an address: the device by its high byte.
    fn device(&mut self, at: u32) -> Result<&mut [u8], u8> {
        match at >> 16 & 0xFE {
            0xA2 => Ok(&mut self.speaker),
            _ if is_extension(at) && self.plugged => Ok(&mut self.extension.memory),
            0xB0 => Ok(&mut self.camera),
            _ => Err(NOTHING_THERE),
        }
    }

    fn write(&mut self, given: &[u8]) -> u8 {
        let Some((&[space, a, b, c, count], data)) = given.split_first_chunk() else {
            return NO_PLACE;
        };
        let at = u32::from_be_bytes([0, a, b, c]);
        let data = &data[..data.len().min(usize::from(count & 31)).min(16)];
        let registers = space & 0x0C != 0;
        let (place, memory) = if !registers {
            (at as usize & 0xFFFF, Ok(&mut self.memory[..]))
        } else {
            (at as usize & 0xFF, self.device(at))
        };
        match memory {
            Ok(memory) => match memory.get_mut(place..place + data.len()) {
                Some(place) => {
                    place.copy_from_slice(data);
                    if registers && is_extension(at) {
                        self.extension.written(at as usize & 0xFF, data.len());
                    }
                    0
                }
                // Registers that are not known take everything.
                None if registers => 0,
                None => NO_PLACE,
            },
            Err(error) => error,
        }
    }

    /// Memory comes in pieces of 16 bytes.
    fn read(&mut self, given: &[u8]) {
        let Some(&[space, a, b, c, high, low]) = given.first_chunk() else {
            return;
        };
        let at = u32::from_be_bytes([0, a, b, c]);
        let count = u32::from(u16::from_be_bytes([high, low]));
        let [x, y] = self.buttons();
        let mut done = 0;
        while done < count {
            let bytes = (count - done).min(16) as usize;
            let from = at.wrapping_add(done);
            let piece = if space & 0x0C == 0 {
                let place = from as usize & 0xFFFF;
                let piece = self.memory.get(place..place + bytes);
                piece.map(<[u8]>::to_vec).ok_or(NO_PLACE)
            } else {
                self.device(from).map(|memory| {
                    let place = from as usize & 0xFF;
                    let end = memory.len().min(place + bytes);
                    let mut piece = memory.get(place..end).unwrap_or_default().to_vec();
                    piece.resize(bytes, 0);
                    piece
                })
            };
            let piece = piece.map(|mut piece| {
                if space & 0x0C != 0 && is_extension(from) {
                    self.extension.scramble(from as usize, &mut piece);
                }
                piece
            });
            let error = piece.as_ref().err().copied().unwrap_or(0);
            let mut report = vec![MEMORY, x, y, (bytes as u8 - 1) << 4 | error];
            report.extend((from as u16).to_be_bytes());
            report.extend(piece.unwrap_or_default());
            report.resize(22, 0);
            self.answers.push_back(report);
            if error != 0 {
                break;
            }
            done += bytes as u32;
        }
    }

    /// What the remote says now, if anything.
    pub fn report(&mut self) -> Option<Vec<u8>> {
        let held = self.held?;
        if self.plugged != held.nunchuk.is_some() {
            self.plugged = held.nunchuk.is_some();
            self.extension = Registers::default();
            self.silent = true;
            self.tell_state();
        }
        if let Some(answer) = self.answers.pop_front() {
            return Some(answer);
        }
        if self.silent {
            return None;
        }
        let report = self.data(&held);
        if !self.always && report == self.last {
            return None;
        }
        self.last.clone_from(&report);
        Some(report)
    }

    fn data(&mut self, held: &Held) -> Vec<u8> {
        let [mut a, mut b] = self.buttons();
        let [x, y, z] = held.acceleration.map(gravity);
        let lamps = if self.sees {
            camera::lamps(held.pointer)
        } else {
            [None; 4]
        };
        let nunchuk = held.nunchuk.map(|nunchuk| {
            let mut data = self.extension.measure(&nunchuk);
            self.extension.scramble(0, &mut data);
            data
        });
        let more = |bytes: usize| {
            let mut data = nunchuk.map_or(Vec::new(), |data| data.to_vec());
            data.resize(bytes, 0);
            data
        };
        // The low bits of the measures are between the buttons.
        let measures = [x, y, z].map(|by| (by >> 2) as u8);
        if matches!(self.kind, 0x31 | 0x33 | 0x35 | 0x37) {
            a |= (x as u8 & 3) << 5;
            b |= (y as u8 >> 1 & 1) << 5 | (z as u8 >> 1 & 1) << 6;
        }
        let mut report = vec![self.kind, a, b];
        match self.kind {
            0x31 => report.extend(measures),
            0x32 => report.extend(more(8)),
            0x33 => {
                report.extend(measures);
                report.extend(camera::extended(&lamps));
            }
            0x34 => report.extend(more(19)),
            0x35 => {
                report.extend(measures);
                report.extend(more(16));
            }
            0x36 => {
                report.extend(camera::basic(&lamps));
                report.extend(more(9));
            }
            0x37 => {
                report.extend(measures);
                report.extend(camera::basic(&lamps));
                report.extend(more(6));
            }
            0x3D => {
                report.truncate(1);
                report.extend(more(21));
            }
            0x3E | 0x3F => {
                let z = (z >> 2) as u8;
                let picture = camera::full(&lamps);
                let half = usize::from(self.half);
                report[0] = 0x3E + half as u8;
                let shifts = [[4, 6], [0, 2]][half];
                report[1] |= (z >> shifts[0] & 3) << 5;
                report[2] |= (z >> shifts[1] & 3) << 5;
                report.push(measures[half]);
                report.extend(&picture[half * 18..][..18]);
                self.half = !self.half;
            }
            _ => {
                report[0] = 0x30;
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_read_in_pieces_and_written() {
        let mut remote = Remote::new(0);
        remote.order(&[READ, 0, 0, 0, 0, 0, 0x2A]);
        let sizes: Vec<u8> = remote.answers.iter().map(|report| report[3]).collect();
        assert_eq!(sizes, [0xF0, 0xF0, 0x90]);
        let whole: Vec<u8> = remote
            .answers
            .iter()
            .flat_map(|r| r[6..].to_vec())
            .collect();
        for (start, bytes) in [(0, 11), (11, 11), (22, 10), (32, 10)] {
            let (sum, block) = whole[start..start + bytes]
                .split_last()
                .unwrap_or((&0, &[]));
            let own = block
                .iter()
                .fold(0x55u8, |sum, byte| sum.wrapping_add(*byte));
            assert_eq!(*sum, own);
        }
        remote.answers.clear();
        remote.order(&[WRITE, 0, 0, 0, 0x30, 2, 7, 8]);
        remote.order(&[READ, 0, 0, 0, 0x30, 0, 2]);
        assert_eq!(remote.answers[0], [DONE, 0, 0, WRITE, 0]);
        assert_eq!(remote.answers[1][3..8], [0x10, 0, 0x30, 7, 8]);
        // Nothing is plugged in, and the memory has an end.
        remote.answers.clear();
        remote.order(&[READ, 4, 0xA4, 0, 0xFA, 0, 6]);
        remote.order(&[READ, 0, 0, 0x17, 0, 0, 1]);
        assert_eq!(remote.answers[0][3] & 15, NOTHING_THERE);
        assert_eq!(remote.answers[1][3] & 15, NO_PLACE);
    }

    #[test]
    fn reports_have_their_lengths_and_come_with_news_only() {
        let mut remote = Remote::new(0);
        let lengths = [
            (0x30, 3),
            (0x31, 6),
            (0x32, 11),
            (0x33, 18),
            (0x34, 22),
            (0x35, 22),
            (0x36, 22),
            (0x37, 22),
            (0x3D, 22),
            (0x3E, 22),
        ];
        for (kind, bytes) in lengths {
            remote.order(&[HOW, 4, kind]);
            assert_eq!(remote.report().map(|report| report.len()), Some(bytes));
            assert!(remote.report().is_some());
        }
        remote.order(&[HOW, 0, 0x31]);
        assert!(remote.report().is_some());
        assert!(remote.report().is_none());
        remote.held = Some(Held {
            buttons: button::A,
            ..Held::default()
        });
        assert_eq!(remote.report().map(|report| report[2] & 0x9F), Some(8));
        // Plugging something in stops the reports until the console chooses again.
        remote.held = Some(Held {
            nunchuk: Some(Nunchuk::default()),
            ..Held::default()
        });
        assert_eq!(remote.report().map(|r| (r[0], r[3])), Some((STATE, 2)));
        assert!(remote.report().is_none());
        remote.order(&[HOW, 0, 0x32]);
        assert_eq!(remote.report().map(|r| r[3]), Some(128));
    }
}
