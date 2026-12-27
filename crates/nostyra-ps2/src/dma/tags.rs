//! Chains: tags in memory tell a channel what to move next, and where the next tag is.

use super::{FROM_SPR, TAG_INTERRUPT, TAG_TOO, TO_SPR, VIF0, VIF1};
use crate::console::Console;
use crate::gif::long;

impl Console {
    pub(super) fn next_tag(&mut self, number: usize) {
        let channel = self.dma.channels[number];
        if matches!(number, FROM_SPR) {
            // A chain with the tags in the data: they are in the scratchpad.
            let tag = self.scratch_quad(channel.sadr);
            let low = long(&tag);
            let to = &mut self.dma.channels[number];
            to.sadr = (to.sadr + 16) & 0x3FFF;
            to.qwc = low as u32 & 0xFFFF;
            to.madr = (low >> 32) as u32 & !15;
            to.chcr = to.chcr & 0xFFFF | low as u32 & 0xFFFF_0000;
            to.last = low >> 28 & 7 == 7 || low >> 31 & 1 != 0 && to.chcr & TAG_INTERRUPT != 0;
            return;
        }
        let ring = (self.ring_reader() == Some(number)).then_some((self.dma.rbor, self.dma.rbsr));
        let mut tag = [0; 16];
        if let Some(from) = self.stretch(channel.tadr, 16) {
            tag.copy_from_slice(from);
        }
        let low = long(&tag);
        let address = (low >> 32) as u32 & !15;
        let to = &mut self.dma.channels[number];
        to.qwc = low as u32 & 0xFFFF;
        to.chcr = to.chcr & 0xFFFF | low as u32 & 0xFFFF_0000;
        let behind = channel.tadr.wrapping_add(16);
        let in_ring = |at: u32| ring.map_or(at, |(base, mask)| base | at & mask);
        let depth = channel.chcr >> 4 & 3;
        let id = low >> 28 & 7;
        to.last = low >> 31 & 1 != 0 && to.chcr & TAG_INTERRUPT != 0;
        let after_data = behind.wrapping_add(to.qwc * 16);
        match id {
            0 => {
                to.madr = address;
                to.tadr = in_ring(behind);
                to.last = true;
            }
            1 => {
                to.madr = in_ring(behind);
                to.tadr = in_ring(after_data);
            }
            2 => {
                to.madr = in_ring(behind);
                to.tadr = address;
            }
            3 | 4 => {
                to.madr = address;
                to.tadr = in_ring(behind);
            }
            5 => {
                to.madr = in_ring(behind);
                to.tadr = address;
                if depth < 2 {
                    to.asr[depth as usize] = after_data;
                    to.chcr = to.chcr & !(3 << 4) | (depth + 1) << 4;
                } else {
                    to.last = true;
                }
            }
            6 => {
                to.madr = in_ring(behind);
                if depth > 0 {
                    to.tadr = to.asr[depth as usize - 1];
                    to.chcr = to.chcr & !(3 << 4) | (depth - 1) << 4;
                } else {
                    to.last = true;
                }
            }
            _ => {
                to.madr = in_ring(behind);
                to.last = true;
            }
        }
        to.moved += 1;
        if channel.chcr & TAG_TOO != 0 {
            match number {
                VIF0 | VIF1 => self.feed_vif(number, &tag[8..]),
                _ => {}
            }
        }
        if number == TO_SPR && channel.chcr & TAG_TOO != 0 {
            self.write_scratch(channel.sadr, &tag);
            let to = &mut self.dma.channels[number];
            to.sadr = (to.sadr + 16) & 0x3FFF;
        }
    }
}
