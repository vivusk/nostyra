//! The connection to one remote: channels inside it, and what goes through them. After the
//! Core Specification 2.0, volume 3, part A (L2CAP), and the HID profile.

use super::remote::Remote;

/// Channels by their purpose.
const CONTROL: u16 = 0x11;
const INTERRUPT: u16 = 0x13;
/// The channel on which channels are opened.
const SIGNALS: u16 = 1;
/// The first numbers for channels of one's own.
const FIRST_CHANNEL: u16 = 0x40;

/// Kinds of signals; the answer to each has the next number.
const REFUSED: u8 = 1;
const OPEN: u8 = 2;
const OPENED: u8 = 3;
const SET_UP: u8 = 4;
const IS_SET_UP: u8 = 5;
const CLOSE: u8 = 6;
const CLOSED: u8 = 7;
const ECHO: u8 = 8;
const ECHOED: u8 = 9;
const ASK: u8 = 10;
const TELL: u8 = 11;

/// In front of reports: from the remote, to it, and to it over the control channel.
const INPUT: u8 = 0xA1;
const OUTPUT: u8 = 0xA2;
const SET_REPORT: u8 = 0x52;

/// The longest message a remote takes: reports are much shorter.
const LONGEST: u16 = 185;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Away,
    /// The console was called and did not answer yet.
    Calling,
    Connected,
    /// Nobody used it yet, or the console sent it away: it calls once somebody does.
    Asleep,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Channel {
    /// The console's number for it; 0 while it is closed.
    pub theirs: u16,
    /// Each side says how it wants the channel.
    pub we_did: bool,
    pub they_did: bool,
}

impl Channel {
    fn is_open(&self) -> bool {
        self.theirs != 0 && self.we_did && self.they_did
    }
}

pub struct Link {
    number: usize,
    pub address: [u8; 6],
    pub state: State,
    pub remote: Remote,
    /// The control channel and the one for reports.
    pub channels: [Channel; 2],
    pub signal: u8,
    /// A message that comes in several packets.
    pub message: Vec<u8>,
}

/// Addresses that nobody else has; the low byte is last here, and first on air.
pub fn address(number: usize) -> [u8; 6] {
    [0x00, 0x1F, 0x19, 0x4E, 0x4F, 0x10 + number as u8]
}

/// The key that remote and console agreed on.
pub fn key(number: usize) -> [u8; 16] {
    [0x4E + number as u8; 16]
}

/// How a remote waits that nobody touched. The first player's is on from the start, so that
/// nobody has to press a button to begin; the others as in reality, or a game would see four
/// players wherever nobody says how many there are.
pub fn resting(number: usize) -> State {
    if number == 0 {
        State::Away
    } else {
        State::Asleep
    }
}

fn half(bytes: &[u8], at: usize) -> u16 {
    match bytes.get(at..at + 2) {
        Some(b) => u16::from_le_bytes([b[0], b[1]]),
        None => 0,
    }
}

impl Link {
    pub fn new(number: usize) -> Self {
        let mut address = address(number);
        address.reverse();
        Self {
            number,
            address,
            state: resting(number),
            remote: Remote::new(number),
            channels: Default::default(),
            signal: 0,
            message: Vec::new(),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.state == State::Connected
    }

    /// Reports can go both ways.
    pub fn is_open(&self) -> bool {
        self.is_connected() && self.channels.iter().all(Channel::is_open)
    }

    pub fn handle_when_connected(&self) -> u16 {
        0x100 + self.number as u16
    }

    /// The chip's number for the connection. None is like this without one.
    pub fn handle(&self) -> u16 {
        if self.is_connected() {
            self.handle_when_connected()
        } else {
            u16::MAX
        }
    }

    pub fn end(&mut self) {
        self.state = State::Away;
        self.channels = Default::default();
        self.message.clear();
        self.remote.start_over();
    }

    /// The console ends the connection.
    pub fn send_away(&mut self) {
        self.end();
        self.state = State::Asleep;
    }

    /// Its batteries were taken out.
    pub fn switch_off(&mut self) {
        self.end();
        self.state = resting(self.number);
    }

    /// The chip begins from new. Who was connected calls again.
    pub fn restart(&mut self) {
        let state = self.state;
        self.end();
        if state == State::Asleep {
            self.state = state;
        }
    }

    /// Somebody uses it.
    pub fn wake(&mut self) {
        if self.state == State::Asleep {
            self.state = State::Away;
        }
    }

    /// It calls, or it is connected and the console did not say yet which player it is.
    pub fn is_on_the_way(&self) -> bool {
        match self.state {
            State::Calling => true,
            State::Connected => self.remote.lamps == 0,
            State::Away => self.remote.held.is_some(),
            State::Asleep => false,
        }
    }

    /// Connected: the remote asks for the first channel.
    pub fn begin(&mut self) -> Vec<u8> {
        self.end();
        self.state = State::Connected;
        self.open(0)
    }

    fn open(&mut self, channel: usize) -> Vec<u8> {
        let kind = [CONTROL, INTERRUPT][channel];
        let ours = FIRST_CHANNEL + channel as u16;
        self.ask(OPEN, &[kind, ours])
    }

    /// A signal of one's own.
    fn ask(&mut self, code: u8, words: &[u16]) -> Vec<u8> {
        self.signal = self.signal.wrapping_add(1).max(1);
        let data: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.signal(code, self.signal, &data)
    }

    fn signal(&self, code: u8, number: u8, data: &[u8]) -> Vec<u8> {
        let mut signal = vec![code, number];
        signal.extend((data.len() as u16).to_le_bytes());
        signal.extend(data);
        self.packet(SIGNALS, &signal)
    }

    fn packet(&self, channel: u16, data: &[u8]) -> Vec<u8> {
        // The first and only part of a message.
        let mut packet = (self.handle() | 0x2000).to_le_bytes().to_vec();
        packet.extend((data.len() as u16 + 4).to_le_bytes());
        packet.extend((data.len() as u16).to_le_bytes());
        packet.extend(channel.to_le_bytes());
        packet.extend(data);
        packet
    }

    /// The packet that takes a report to the console.
    pub fn input(&self, report: &[u8]) -> Vec<u8> {
        let mut data = vec![INPUT];
        data.extend(report);
        self.packet(self.channels[1].theirs, &data)
    }

    /// Takes a packet, and gives the ones that answer it.
    pub fn take(&mut self, goes_on: bool, part: &[u8], strange: &mut Vec<String>) -> Vec<Vec<u8>> {
        if !goes_on {
            self.message.clear();
        }
        self.message.extend(part);
        let bytes = usize::from(half(&self.message, 0));
        if self.message.len() < 4 + bytes {
            return Vec::new();
        }
        let message = std::mem::take(&mut self.message);
        let data = &message[4..4 + bytes];
        match half(&message, 2) {
            SIGNALS => self.take_signals(data, strange),
            channel => {
                let is_control = channel == FIRST_CHANNEL;
                let mut answers = Vec::new();
                match data.split_first() {
                    Some((&OUTPUT, report)) => self.remote.order(report),
                    Some((&SET_REPORT, report)) if is_control => {
                        self.remote.order(report);
                        // "Successful."
                        answers.push(self.packet(self.channels[0].theirs, &[0]));
                    }
                    _ => strange.push(format!("message {data:02X?} to channel {channel:X}")),
                }
                while let Some(report) = self.remote.answers.pop_front() {
                    answers.push(self.input(&report));
                }
                answers
            }
        }
    }

    fn take_signals(&mut self, mut data: &[u8], strange: &mut Vec<String>) -> Vec<Vec<u8>> {
        let mut answers = Vec::new();
        while let Some((&[code, number, low, high], rest)) = data.split_first_chunk() {
            let bytes = usize::from(u16::from_le_bytes([low, high])).min(rest.len());
            let (given, after) = rest.split_at(bytes);
            data = after;
            self.take_signal(code, number, given, &mut answers, strange);
        }
        answers
    }

    /// The place of a channel by the remote's number for it.
    fn by_ours(&self, ours: u16) -> Option<usize> {
        let place = usize::from(ours.wrapping_sub(FIRST_CHANNEL));
        (place < self.channels.len()).then_some(place)
    }

    fn take_signal(
        &mut self,
        code: u8,
        number: u8,
        given: &[u8],
        answers: &mut Vec<Vec<u8>>,
        strange: &mut Vec<String>,
    ) {
        let (a, b, c) = (half(given, 0), half(given, 2), half(given, 4));
        let words = |words: &[u16]| -> Vec<u8> {
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        };
        match code {
            // The console opens a channel by itself.
            OPEN => {
                let place = [CONTROL, INTERRUPT].iter().position(|kind| *kind == a);
                let Some(place) = place else {
                    // Nothing of that kind here.
                    answers.push(self.signal(OPENED, number, &words(&[0, b, 2, 0])));
                    return;
                };
                self.channels[place] = Channel {
                    theirs: b,
                    ..Channel::default()
                };
                let ours = FIRST_CHANNEL + place as u16;
                answers.push(self.signal(OPENED, number, &words(&[ours, b, 0, 0])));
                answers.push(self.set_up(place));
            }
            OPENED => {
                // Zero is yes, one is "wait".
                if let (Some(place), 0) = (self.by_ours(b), c) {
                    self.channels[place] = Channel {
                        theirs: a,
                        ..Channel::default()
                    };
                    answers.push(self.set_up(place));
                }
            }
            SET_UP => {
                let Some(place) = self.by_ours(a) else {
                    answers.push(self.signal(REFUSED, number, &words(&[2, a, 0])));
                    return;
                };
                let theirs = self.channels[place].theirs;
                let mut answer = words(&[theirs, 0, 0]);
                // Whatever it wants is fine.
                answer.extend(given.get(4..).unwrap_or_default());
                answers.push(self.signal(IS_SET_UP, number, &answer));
                self.channels[place].they_did = true;
                self.go_on(place, answers);
            }
            IS_SET_UP => {
                if let Some(place) = self.by_ours(a) {
                    self.channels[place].we_did = true;
                    self.go_on(place, answers);
                }
            }
            CLOSE => {
                answers.push(self.signal(CLOSED, number, &words(&[a, b])));
                if let Some(place) = self.by_ours(a) {
                    self.channels[place] = Channel::default();
                }
            }
            ECHO => answers.push(self.signal(ECHOED, number, given)),
            // Abilities: none of those that came later.
            ASK => answers.push(self.signal(TELL, number, &words(&[a, 1]))),
            CLOSED | ECHOED | TELL => {}
            _ => strange.push(format!("signal {code:X} {given:02X?}")),
        }
    }

    fn set_up(&mut self, place: usize) -> Vec<u8> {
        let theirs = self.channels[place].theirs;
        // Option 1, two bytes: the longest message.
        self.ask(SET_UP, &[theirs, 0, 0x0201, LONGEST])
    }

    /// After the control channel comes the other.
    fn go_on(&mut self, place: usize, answers: &mut Vec<Vec<u8>>) {
        if place == 0 && self.channels[0].is_open() && self.channels[1].theirs == 0 {
            answers.push(self.open(1));
        }
    }
}
