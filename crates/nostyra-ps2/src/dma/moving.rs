//! What a channel does with a stretch of data: out of memory or into it, and to or from the
//! unit at the other end.

use super::{Channel, FROM_SPR, GIF, TO_SPR, VIF0, VIF1};
use crate::bus::{RAM_BYTES, SCRATCH_BYTES};
use crate::console::Console;

impl Console {
    pub(super) fn scratch_quad(&self, at: u32) -> [u8; 16] {
        let from = RAM_BYTES + (at as usize & (SCRATCH_BYTES - 16));
        let mut quad = [0; 16];
        quad.copy_from_slice(&self.memory[from..from + 16]);
        quad
    }

    pub(super) fn write_scratch(&mut self, at: u32, data: &[u8]) {
        for (i, quad) in data.as_chunks::<16>().0.iter().enumerate() {
            let to = RAM_BYTES + ((at as usize + i * 16) & (SCRATCH_BYTES - 16));
            self.memory[to..to + 16].copy_from_slice(quad);
        }
    }

    /// The data of a channel, out of memory; what is not there is zero.
    fn collect(&mut self, number: usize, channel: Channel) -> Vec<u8> {
        let bytes = channel.qwc as usize * 16;
        let mut data = std::mem::take(&mut self.moving);
        data.clear();
        data.reserve(bytes);
        let ring = (self.ring_reader() == Some(number)
            && channel.madr & !self.dma.rbsr == self.dma.rbor)
            .then_some((self.dma.rbor, self.dma.rbsr));
        let mut at = channel.madr;
        while data.len() < bytes {
            let mut count = bytes - data.len();
            // Up to the end of the ring, of the scratchpad, of memory.
            if let Some((_, mask)) = ring {
                count = count.min((mask - (at & mask) + 16) as usize & !15).max(16);
            }
            if at >> 31 != 0 {
                count = count.min(SCRATCH_BYTES - (at as usize & (SCRATCH_BYTES - 1)));
            } else {
                let physical = at as usize & 0x1FFF_FFFF;
                if physical < RAM_BYTES {
                    count = count.min(RAM_BYTES - physical);
                }
            }
            match self.stretch(at, count) {
                Some(from) => data.extend_from_slice(from),
                None => data.resize(data.len() + count, 0),
            }
            at = at.wrapping_add(count as u32);
            if let Some((base, mask)) = ring {
                at = base | at & mask;
            }
        }
        data
    }

    pub(super) fn move_data(&mut self, number: usize, channel: Channel, into_ring: bool) {
        match number {
            VIF1 if channel.chcr & 1 == 0 => self.receive_from_screen(channel),
            VIF0 | VIF1 | GIF => {
                let data = self.collect(number, channel);
                if number == GIF {
                    self.feed_third_path(&data);
                } else {
                    self.feed_vif(number, &data);
                }
                self.moving = data;
            }
            TO_SPR => {
                let data = self.collect(number, channel);
                self.write_scratch(channel.sadr, &data);
                self.moving = data;
                let to = &mut self.dma.channels[number];
                to.sadr = (to.sadr + channel.qwc * 16) & 0x3FFF;
            }
            _ => self.out_of_scratch(channel, into_ring),
        }
    }

    fn out_of_scratch(&mut self, channel: Channel, into_ring: bool) {
        let mut to = channel.madr;
        for i in 0..channel.qwc {
            let quad = self.scratch_quad(channel.sadr + i * 16);
            if into_ring {
                to = self.dma.rbor | to & self.dma.rbsr;
            }
            let place = to;
            if let Some(memory) = self.stretch(place, 16) {
                memory.copy_from_slice(&quad);
            }
            self.memory_changed(place, 16);
            to = to.wrapping_add(16);
        }
        let from = &mut self.dma.channels[FROM_SPR];
        from.sadr = (from.sadr + channel.qwc * 16) & 0x3FFF;
    }

    /// A picture that the graphics chip sends back.
    fn receive_from_screen(&mut self, channel: Channel) {
        let bytes = channel.qwc as usize * 16;
        let mut data = std::mem::take(self.gs.outgoing());
        data.resize(data.len().max(bytes), 0);
        if let Some(to) = self.stretch(channel.madr, bytes) {
            to.copy_from_slice(&data[..bytes]);
        }
        self.memory_changed(channel.madr, bytes as u32);
        data.drain(..bytes);
        *self.gs.outgoing() = data;
    }
}
