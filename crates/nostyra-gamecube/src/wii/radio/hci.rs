//! Commands to the Bluetooth chip and the events that answer them. The numbers are those of the
//! Core Specification 2.0, volume 2, part E, chapter 7.

use super::link::{self, Link, State};
use super::{remote, Radio};

/// Events.
const CONNECTED: u8 = 0x03;
const CALLED: u8 = 0x04;
const DISCONNECTED: u8 = 0x05;
const PROVEN: u8 = 0x06;
const NAME: u8 = 0x07;
const ENCRYPTED: u8 = 0x08;
const FEATURES: u8 = 0x0B;
const VERSION: u8 = 0x0C;
const COMPLETE: u8 = 0x0E;
const STATUS: u8 = 0x0F;
const ROLE: u8 = 0x12;
const MODE: u8 = 0x14;
const KEYS: u8 = 0x15;
const ASKS_PIN: u8 = 0x16;
const ASKS_KEY: u8 = 0x17;
const NEW_KEY: u8 = 0x18;
const CLOCK: u8 = 0x1C;
const PACKETS: u8 = 0x1D;

/// Mistakes.
const NO_CONNECTION: u8 = 0x02;
const ENDED_BY_US: u8 = 0x16;

/// The longest packet of data: a DH5, the longest one before the quicker rates came.
const DATA_BYTES: u16 = 339;
const DATA_PACKETS: u16 = 10;
/// Version 2.0, and the maker, Broadcom, by the list of assigned numbers.
const VERSIONS: [u8; 8] = [3, 0, 0, 3, 0x0F, 0, 0, 0];
/// Packets of three and five slots, encryption, change of roles, hold, sniff; signal strength.
const ABILITIES: [u8; 8] = [0xFF, 0x02, 0, 0, 0, 0, 0, 0];
/// This console's address: made up.
const ADDRESS: [u8; 6] = [0x01, 0x4F, 0x4E, 0x19, 0x1F, 0x00];

impl Radio {
    pub(super) fn event(&mut self, code: u8, parameters: &[u8]) {
        let mut packet = vec![code, parameters.len() as u8];
        packet.extend(parameters);
        self.events.push(packet);
    }

    /// The command is done, and this came of it.
    fn complete(&mut self, command: u16, result: &[u8]) {
        let [low, high] = command.to_le_bytes();
        let mut parameters = vec![1, low, high];
        parameters.extend(result);
        self.event(COMPLETE, &parameters);
    }

    /// The command was understood, and events will tell more.
    fn begun(&mut self, command: u16, status: u8) {
        let [low, high] = command.to_le_bytes();
        self.event(STATUS, &[status, 1, low, high]);
    }

    fn by_address(&self, address: &[u8]) -> Option<usize> {
        self.links
            .iter()
            .position(|link| link.address[..] == *address)
    }

    /// A remote that is held and not connected calls, once the console listens. They come one
    /// after the other: programs count players in the order in which they are connected.
    pub(super) fn call_console(&mut self, number: usize) {
        let (before, rest) = self.links.split_at_mut(number);
        let link = &mut rest[0];
        let Some(held) = link.remote.held else {
            if link.is_connected() {
                // Its batteries are gone.
                let [low, high] = link.handle().to_le_bytes();
                link.end();
                self.event(DISCONNECTED, &[0, low, high, 0x08]);
            } else if link.state == State::Asleep {
                link.state = State::Away;
            }
            return;
        };
        if link.state == State::Asleep && held.buttons != 0 {
            link.state = State::Away;
        }
        let is_next = !before.iter().any(Link::is_on_the_way);
        if self.listens && link.state == State::Away && is_next {
            link.state = State::Calling;
            let mut parameters = link.address.to_vec();
            parameters.extend(remote::CLASS);
            parameters.push(1);
            self.event(CALLED, &parameters);
        }
    }

    /// The program sends a command.
    pub(super) fn command(&mut self, packet: &[u8]) {
        let Some((&[low, high, _], given)) = packet.split_first_chunk() else {
            return;
        };
        let command = u16::from_le_bytes([low, high]);
        let byte = |at: usize| given.get(at).copied().unwrap_or(0);
        let handle = [byte(0), byte(1)];
        let connected = {
            let handle = u16::from_le_bytes(handle) & 0xFFF;
            self.links.iter().position(|link| link.handle() == handle)
        };
        let address = given.get(..6).unwrap_or_default().to_vec();
        let called = self.by_address(&address);
        match command {
            // Looking for new remotes: nobody is there.
            0x0401 => {
                self.begun(command, 0);
                self.event(0x01, &[0]);
            }
            // Connecting, by the console: remotes call by themselves.
            0x0405 => {
                self.begun(command, 0);
                let mut parameters = vec![0x04, 0, 0];
                parameters.extend(&address);
                parameters.extend([1, 0]);
                self.event(CONNECTED, &parameters);
            }
            0x0406 => match connected {
                Some(number) => {
                    self.begun(command, 0);
                    self.links[number].send_away();
                    self.event(DISCONNECTED, &[0, handle[0], handle[1], ENDED_BY_US]);
                }
                None => self.begun(command, NO_CONNECTION),
            },
            0x0409 => match called {
                Some(number) if self.links[number].state == State::Calling => {
                    self.begun(command, 0);
                    self.accept(number, byte(6));
                }
                _ => self.begun(command, NO_CONNECTION),
            },
            0x040A => {
                self.begun(command, 0);
                if let Some(number) = called {
                    self.links[number].send_away();
                }
            }
            // The key of a remote, or none. Every key is right.
            0x040B..=0x040E => {
                let mut result = vec![0];
                result.extend(&address);
                self.complete(command, &result);
                let Some(number) = called else {
                    return;
                };
                if command == 0x040C {
                    self.event(ASKS_PIN, &address);
                    return;
                }
                if command == 0x040D {
                    let mut parameters = address;
                    parameters.extend(link::key(number));
                    parameters.push(0);
                    self.event(NEW_KEY, &parameters);
                }
                let [low, high] = self.links[number].handle().to_le_bytes();
                let status = if command == 0x040E { 0x06 } else { 0 };
                self.event(PROVEN, &[status, low, high]);
            }
            0x040F => {
                self.begun(command, 0);
                self.event(PACKETS, &[0, handle[0], handle[1], byte(2), byte(3)]);
            }
            0x0411 => match connected {
                Some(number) => {
                    self.begun(command, 0);
                    let address = self.links[number].address;
                    self.event(ASKS_KEY, &address);
                }
                None => self.begun(command, NO_CONNECTION),
            },
            0x0413 => {
                self.begun(command, 0);
                self.event(ENCRYPTED, &[0, handle[0], handle[1], byte(2)]);
            }
            0x0419 => {
                self.begun(command, 0);
                let mut parameters = vec![if called.is_some() { 0 } else { 0x04 }];
                parameters.extend(&address);
                parameters.extend(remote::NAME);
                parameters.resize(255, 0);
                self.event(NAME, &parameters);
            }
            0x041B => {
                self.begun(command, 0);
                let mut parameters = vec![0, handle[0], handle[1]];
                parameters.extend(remote::ABILITIES);
                self.event(FEATURES, &parameters);
            }
            0x041D => {
                self.begun(command, 0);
                self.event(VERSION, &[0, handle[0], handle[1], 2, 0x0F, 0, 0, 0]);
            }
            0x041F => {
                self.begun(command, 0);
                self.event(CLOCK, &[0, handle[0], handle[1], 0, 0]);
            }
            // Sniffing: the remote is only heard now and then. And the end of it.
            0x0803 => {
                self.begun(command, 0);
                self.event(MODE, &[0, handle[0], handle[1], 2, byte(2), byte(3)]);
            }
            0x0804 => {
                self.begun(command, 0);
                self.event(MODE, &[0, handle[0], handle[1], 0, 0, 0]);
            }
            0x080B => {
                self.begun(command, 0);
                let mut parameters = vec![0];
                parameters.extend(&address);
                parameters.push(byte(6));
                self.event(ROLE, &parameters);
            }
            // Settings of one connection.
            0x0809 | 0x080C | 0x080D | 0x0C27 | 0x0C28 | 0x0C2D | 0x0C36 | 0x0C37 | 0x1401
            | 0x1405 => {
                let mut result = vec![0, handle[0], handle[1], 0, 0];
                let more = match command {
                    0x080C | 0x0C27 | 0x0C36 => 2,
                    0x0809 | 0x0C2D | 0x1405 => 1,
                    _ => 0,
                };
                result.truncate(3 + more);
                self.complete(command, &result);
            }
            0x0C03 => {
                self.links.iter_mut().for_each(Link::end);
                self.listens = false;
                self.data.packets.clear();
                self.complete(command, &[0]);
            }
            // The keys that the chip keeps, by address, or all.
            0x0C0D => {
                let all = byte(6) & 1 != 0;
                let wanted: Vec<usize> = (0..self.links.len())
                    .filter(|&i| all || Some(i) == called)
                    .collect();
                for &number in &wanted {
                    let mut parameters = vec![1];
                    parameters.extend(self.links[number].address);
                    parameters.extend(link::key(number));
                    self.event(KEYS, &parameters);
                }
                self.complete(command, &[0, 16, 0, wanted.len() as u8, 0]);
            }
            0x0C11 => self.complete(command, &[0, byte(0)]),
            0x0C12 => self.complete(command, &[0, 0, 0]),
            0x0C14 => {
                let mut result = vec![0];
                result.resize(249, 0);
                self.complete(command, &result);
            }
            0x0C19 => self.complete(command, &[0, if self.listens { 2 } else { 0 }]),
            0x0C1A => {
                self.listens = byte(0) & 2 != 0;
                self.complete(command, &[0]);
            }
            0x0C23 => {
                let [a, b, c] = self.class;
                self.complete(command, &[0, a, b, c]);
            }
            0x0C24 => {
                self.class = [byte(0), byte(1), byte(2)];
                self.complete(command, &[0]);
            }
            // More settings, none of which changes what a remote does. The chip's own ones are
            // the group from 0xFC00 on.
            0x0402
            | 0x0C01
            | 0x0C05
            | 0x0C13
            | 0x0C16
            | 0x0C18
            | 0x0C1C
            | 0x0C1E
            | 0x0C20
            | 0x0C22
            | 0x0C26
            | 0x0C2F
            | 0x0C31
            | 0x0C33
            | 0x0C3A
            | 0x0C43
            | 0x0C45
            | 0x0C47
            | 0x080F
            | 0xFC00.. => self.complete(command, &[0]),
            // The program has room again; nothing answers this one.
            0x0C35 => {}
            0x1001 => {
                let mut result = vec![0];
                result.extend(VERSIONS);
                self.complete(command, &result);
            }
            0x1003 => {
                let mut result = vec![0];
                result.extend(ABILITIES);
                self.complete(command, &result);
            }
            0x1005 => {
                let [bytes_low, bytes_high] = DATA_BYTES.to_le_bytes();
                let [count_low, count_high] = DATA_PACKETS.to_le_bytes();
                let result = [0, bytes_low, bytes_high, 0, count_low, count_high, 0, 0];
                self.complete(command, &result);
            }
            0x1009 => {
                let mut result = vec![0];
                result.extend(ADDRESS);
                self.complete(command, &result);
            }
            _ => {
                self.strange
                    .push(format!("Bluetooth command {command:04X}"));
                // There is no such command.
                self.complete(command, &[1]);
            }
        }
    }

    fn accept(&mut self, number: usize, role: u8) {
        let link = &mut self.links[number];
        let [low, high] = link.handle_when_connected().to_le_bytes();
        let address = link.address;
        let calls = link.begin();
        let mut parameters = vec![0, low, high];
        parameters.extend(address);
        parameters.extend([1, 0]);
        self.event(CONNECTED, &parameters);
        if role == 0 {
            let mut parameters = vec![0];
            parameters.extend(address);
            parameters.push(0);
            self.event(ROLE, &parameters);
        }
        self.data.push(calls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wii::radio::remote::{button, Held};

    /// The remote whose call waits for an answer.
    fn caller(radio: &mut Radio) -> Option<usize> {
        (0..4).for_each(|number| radio.call_console(number));
        let calling = |link: &Link| link.state == State::Calling;
        assert!(radio.links.iter().filter(|link| calling(link)).count() <= 1);
        radio.links.iter().position(calling)
    }

    fn accept(radio: &mut Radio, number: usize) {
        let mut command = vec![0x09, 0x04, 7];
        command.extend(radio.links[number].address);
        command.push(1);
        radio.command(&command);
        assert!(radio.links[number].is_connected());
    }

    #[test]
    fn remotes_come_in_the_order_of_their_players() {
        let mut radio = Radio::default();
        for number in [0, 2, 3] {
            radio.hold(number, Some(Held::default()));
        }
        assert_eq!(caller(&mut radio), None);
        radio.command(&[0x1A, 0x0C, 1, 2]);
        for number in [0, 2, 3] {
            assert_eq!(caller(&mut radio), Some(number));
            accept(&mut radio, number);
            // The next one waits until this one has its lamp.
            assert_eq!(caller(&mut radio), None);
            radio.links[number].remote.order(&[0x11, 0x10]);
        }
        assert_eq!(caller(&mut radio), None);
    }

    #[test]
    fn a_remote_that_was_sent_away_calls_again_after_a_button() {
        let mut radio = Radio::default();
        radio.hold(0, Some(Held::default()));
        radio.hold(1, Some(Held::default()));
        radio.command(&[0x1A, 0x0C, 1, 2]);
        assert_eq!(caller(&mut radio), Some(0));
        accept(&mut radio, 0);
        let [low, high] = radio.links[0].handle().to_le_bytes();
        radio.command(&[0x06, 0x04, 3, low, high, 0x13]);
        // It keeps nobody else waiting.
        assert_eq!(caller(&mut radio), Some(1));
        accept(&mut radio, 1);
        radio.links[1].remote.order(&[0x11, 0x20]);
        assert_eq!(caller(&mut radio), None);
        let buttons = button::A;
        radio.hold(
            0,
            Some(Held {
                buttons,
                ..Held::default()
            }),
        );
        assert_eq!(caller(&mut radio), Some(0));
    }
}
