//! The serial port for pads and memory cards. A program writes what it wants to send, up to
//! sixteen parts for one port each, and starts it; the answers come back all at once.

use super::{card, dma, pad, Due, Side};

const LINE: u32 = 17;
/// Cycles for a byte there and back: eight bits at 48 MHz, divided by what stands in bits
/// 16 to 23 of the port's first register. Pads have 192 there, which makes 250 kHz, and
/// memory cards two. Those need a moment for each byte; how long is a guess.
fn byte_time(port: u32) -> u64 {
    let divider = u64::from((port >> 16 & 0xFF).max(1));
    (divider * 8 * 36_864 / 48_000).max(74)
}

/// The first answer register: every part was answered, or some were not. Those have a bit
/// each from bit 16 on, which is where the pad modules of games look.
const CONNECTED: u32 = 0x1100;
const NOTHING: u32 = 0xD100;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Serial {
    parts: [u32; 16],
    ports: [u32; 8],
    control: u32,
    answers: [u32; 3],
    stat: u32,
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    outgoing_at: usize,
    /// The words of each part, if the DMA controller brought them: every part begins a
    /// block of its own then.
    block: usize,
    /// Somebody waits for the answers with the DMA controller.
    wanted: bool,
    pub pads: [pad::Pad; 2],
    pub cards: [card::Card; 2],
}

kept!(Serial {
    parts,
    ports,
    control,
    answers,
    stat,
    incoming,
    outgoing,
    outgoing_at,
    block,
    wanted,
    pads,
    cards
});

impl Side {
    pub fn read_serial(&mut self, at: u32, bytes: u32) -> u32 {
        let serial = &mut self.serial;
        let word = match at & 0xFC {
            0x64 => {
                let mut word = 0;
                for i in 0..bytes {
                    word |= u32::from(serial.next()) << (i * 8);
                }
                return word;
            }
            place @ 0x00..=0x3C => serial.parts[place as usize / 4],
            place @ 0x40..=0x5C => serial.ports[(place as usize - 0x40) / 4],
            0x68 => serial.control,
            place @ 0x6C..=0x74 => serial.answers[(place as usize - 0x6C) / 4],
            0x80 => serial.stat,
            _ => 0,
        };
        word >> (at % 4 * 8)
    }

    pub fn write_serial(&mut self, at: u32, value: u32) {
        let serial = &mut self.serial;
        match at & 0xFC {
            place @ 0x00..=0x3C => serial.parts[place as usize / 4] = value,
            place @ 0x40..=0x5C => serial.ports[(place as usize - 0x40) / 4] = value,
            0x60 => serial.incoming.push(value as u8),
            0x68 => {
                serial.control = value & !1;
                // Empties the queues. Programs leave these bits set when they start.
                if value & 0xD == 0xC {
                    serial.incoming.clear();
                    serial.outgoing.clear();
                    serial.outgoing_at = 0;
                    serial.block = 0;
                }
                if value & 1 != 0 {
                    self.exchange();
                }
            }
            0x80 => serial.stat &= !value,
            _ => {}
        }
    }

    pub fn serial_dma_in(&mut self) {
        let channel = self.dma.channels[dma::TO_SERIAL];
        let data = self.stretch(channel.madr, channel.words() * 4).to_vec();
        self.serial.block = (channel.bcr & 0xFFFF) as usize * 4;
        self.serial.incoming.extend(data);
    }

    pub fn serial_dma_out(&mut self) {
        self.serial.wanted = true;
        if self.serial.outgoing_at < self.serial.outgoing.len() {
            self.send_answers();
        }
    }

    /// Puts the answers into memory.
    fn send_answers(&mut self) {
        self.serial.wanted = false;
        let channel = self.dma.channels[dma::FROM_SERIAL];
        let count = channel.words() as usize * 4;
        let data: Vec<u8> = (0..count).map(|_| self.serial.next()).collect();
        self.put(channel.madr, &data);
        self.plan(channel.words().max(16).into(), Due::Dma(dma::FROM_SERIAL));
    }

    /// Sends all parts and works out what comes back.
    fn exchange(&mut self) {
        let serial = &mut self.serial;
        let sent = std::mem::take(&mut serial.incoming);
        serial.outgoing.clear();
        serial.outgoing_at = 0;
        let (mut at, mut time, mut missing) = (0, 0, 0);
        for (i, part) in serial.parts.into_iter().enumerate() {
            if part == 0 {
                break;
            }
            let port = part as usize & 1;
            // How long it really is, with the byte that says who is meant.
            let length = (part >> 18 & 0x1FF) as usize;
            let end = (at + length).min(sent.len());
            let mut data = sent[at.min(end)..end].to_vec();
            data.resize(length, 0);
            let first = data.first().copied().unwrap_or(0);
            let held = self.held[port];
            let answer = match first {
                0x01 if held.plugged => serial.pads[port].answer(&data, held.buttons, held.sticks),
                0x81 => serial.cards[port].answer(&data),
                _ => None,
            };
            missing |= u32::from(answer.is_none()) << i;
            let mut answer = answer.unwrap_or_default();
            answer.resize(length, 0xFF);
            let step = if serial.block > 0 {
                answer.resize(serial.block.max(length), 0);
                serial.block
            } else {
                length
            };
            serial.outgoing.extend(answer);
            at += step;
            time += length as u64 * byte_time(serial.ports[(part as usize & 3) * 2]);
        }
        serial.block = 0;
        serial.parts = [0; 16];
        let first = match missing {
            0 => CONNECTED,
            _ => NOTHING | missing << 16,
        };
        serial.answers = [first, 0xF, 0];
        self.plan(time.max(74), Due::Serial);
    }

    pub fn serial_done(&mut self) {
        self.serial.stat |= 1;
        self.interrupt(LINE);
        if self.serial.wanted {
            self.send_answers();
        }
    }
}

impl Serial {
    pub fn is_possible(&self) -> bool {
        self.outgoing_at <= 1 << 30
            && self.block <= 1 << 20
            && self.cards.iter().all(card::Card::is_possible)
    }

    fn next(&mut self) -> u8 {
        let byte = self.outgoing.get(self.outgoing_at).copied().unwrap_or(0);
        self.outgoing_at += 1;
        byte
    }
}
