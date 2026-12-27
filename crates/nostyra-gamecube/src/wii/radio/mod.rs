//! The Bluetooth chip, as programs find it behind `/dev/usb/oh1/57e/305`, and the Wii Remotes
//! that it reaches. After WiiBrew, "/dev/usb/oh1", and the Bluetooth Core Specification 2.0,
//! volume 2, part E (commands and events) and volume 4, part B (USB).

mod camera;
mod extension;
mod hci;
pub(super) mod link;
pub mod remote;

use std::collections::VecDeque;

use super::ios::{error, soon, word, Answer, Call, Ios, Span, MOST_ORDERS};
use super::ipc::TO_ANSWER;
use crate::console::Console;
use link::Link;
use remote::Held;

/// The kinds of questions to a USB device, and the ways into the chip: events come out of one,
/// data goes in and out of two others.
const CONTROL: u32 = 0;
const BULK: u32 = 1;
const INTERRUPT: u32 = 2;
const EVENTS: u8 = 0x81;
const DATA: u8 = 0x82;

/// How often a remote says how it is held: 200 times a second, as with Nintendo's settings.
pub const REPORTS: u64 = 200;
/// What the program did not fetch yet; more is lost, as on air.
const MOST_WAITING: usize = 32;

pub const REMOTES: usize = 4;

/// The way to the program: what waits to be fetched, and orders that wait for something.
#[derive(Default)]
pub(super) struct Queue {
    pub packets: VecDeque<Vec<u8>>,
    pub orders: VecDeque<(u32, Span)>,
}

impl Queue {
    fn push(&mut self, packet: Vec<u8>) {
        if self.packets.len() < MOST_WAITING {
            self.packets.push_back(packet);
        }
    }

    /// The order gets the next packet.
    fn wait(&mut self, order: u32, to: Span) -> Answer {
        if self.orders.len() >= MOST_ORDERS {
            return soon(error::NO_ROOM);
        }
        self.orders.push_back((order, to));
        None
    }

    fn deliver(&mut self, console: &mut Console, done: &mut Vec<(u32, i32)>) {
        while let (Some(_), Some(_)) = (self.packets.front(), self.orders.front()) {
            let packet = self.packets.pop_front().unwrap_or_default();
            let (order, to) = self.orders.pop_front().unwrap_or_default();
            done.push((order, console.give(to, &packet) as i32));
        }
    }
}

pub struct Radio {
    pub(super) events: Queue,
    pub(super) data: Queue,
    pub(super) links: [Link; REMOTES],
    /// Whether remotes may call the console: bit 1 of the scan setting.
    pub(super) listens: bool,
    /// The name and class that the program gave the console.
    pub(super) class: [u8; 3],
    /// Notes for whoever looks for mistakes.
    strange: Vec<String>,
}

impl Default for Radio {
    fn default() -> Self {
        Self {
            events: Queue::default(),
            data: Queue::default(),
            links: std::array::from_fn(Link::new),
            listens: false,
            class: [0; 3],
            strange: Vec::new(),
        }
    }
}

impl Radio {
    /// How the remotes are held from now on; `None` is one without batteries.
    pub fn hold(&mut self, number: usize, held: Option<Held>) {
        if let Some(link) = self.links.get_mut(number) {
            link.remote.held = held;
        }
    }

    /// Somebody uses the remote.
    pub fn wake(&mut self, number: usize) {
        if let Some(link) = self.links.get_mut(number) {
            link.wake();
        }
    }

    pub fn rumbles(&self, number: usize) -> bool {
        self.links
            .get(number)
            .is_some_and(|link| link.is_connected() && link.remote.rumbles)
    }

    /// A moment passed: remotes call the console, and say how they are held.
    pub fn moment(&mut self, ram: &[u8]) {
        self.look_for_tables(ram, false);
        for i in 0..REMOTES {
            self.call_console(i);
            let link = &mut self.links[i];
            if link.is_open() && self.data.packets.len() < MOST_WAITING / 2 {
                if let Some(report) = link.remote.report() {
                    let packet = link.input(&report);
                    self.data.push(packet);
                }
            }
        }
    }

    /// For a Nunchuk that was given a new key.
    fn look_for_tables(&mut self, ram: &[u8], only_new: bool) {
        for link in &mut self.links {
            if only_new && !link.remote.extension.is_new_key() {
                continue;
            }
            if !link.remote.extension.look_for_tables(ram) {
                self.strange.push("no tables for the Nunchuk's key".into());
            }
        }
    }

    /// Data that the program sends to a remote.
    fn take_data(&mut self, packet: &[u8]) {
        let half = |at: usize| match packet.get(at..at + 2) {
            Some(b) => u16::from_le_bytes([b[0], b[1]]),
            None => 0,
        };
        let handle = half(0) & 0xFFF;
        let Some(link) = self.links.iter_mut().find(|link| link.handle() == handle) else {
            return;
        };
        let part = packet.get(4..).unwrap_or_default();
        let answers = link.take(half(0) >> 12 & 3 == 1, part, &mut self.strange);
        for answer in answers {
            self.data.push(answer);
        }
        // The packet left the chip.
        let [low, high] = handle.to_le_bytes();
        self.event(0x13, &[1, low, high, 1, 0]);
    }
}

impl Ios {
    pub fn radio(&mut self, console: &mut Console, call: &Call, order: u32) -> Answer {
        let span = call.wanted(0);
        let way = console.bytes(call.given(0)).first().copied().unwrap_or(0);
        let answer = match (call.number, way) {
            (CONTROL, _) => {
                let command = console.bytes(span);
                self.radio.command(&command);
                Some((span.bytes as i32, TO_ANSWER))
            }
            (INTERRUPT, EVENTS) => self.radio.events.wait(order, span),
            (BULK, DATA) => self.radio.data.wait(order, span),
            (BULK, 0..0x80) => {
                let packet = console.bytes(span);
                self.radio.take_data(&packet);
                // At once: the program may read from the Nunchuk before the next moment.
                self.radio.look_for_tables(&console.ram, true);
                Some((span.bytes as i32, TO_ANSWER))
            }
            (number, _) => {
                console.note(|| format!("Bluetooth question {number}, {way:X}"));
                soon(error::INVALID)
            }
        };
        self.deliver_radio(console);
        answer
    }

    /// Gives waiting orders what there is for them.
    pub fn deliver_radio(&mut self, console: &mut Console) {
        self.radio.events.deliver(console, &mut self.done);
        self.radio.data.deliver(console, &mut self.done);
        for text in self.radio.strange.drain(..) {
            console.note(|| text);
        }
    }
}

/// The list of known remotes for the console's settings: how many, then an address and a name
/// for each of ten, and more that only matters while the console runs.
pub fn known_remotes() -> Vec<u8> {
    let mut list = vec![0; 0x461];
    list[0] = REMOTES as u8;
    for number in 0..REMOTES {
        let entry = &mut list[1 + 0x46 * number..][..0x46];
        entry[..6].copy_from_slice(&link::address(number));
        entry[6..6 + remote::NAME.len()].copy_from_slice(remote::NAME);
    }
    debug_assert_eq!(word(&list, 0) >> 24, REMOTES as u32);
    list
}
