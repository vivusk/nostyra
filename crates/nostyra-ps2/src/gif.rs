//! The way of packets to the graphics chip. Each of the three paths may stop in the
//! middle of a packet and go on with the next data.

use crate::console::Console;
use crate::dma::GIF;
use crate::gs::Gs;

/// Where a path is in its packet.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Path {
    /// Loops still to come, and the register in the loop.
    loops: u32,
    register: u32,
    count: u32,
    kind: u32,
    descriptors: u64,
    /// The packet ends with this tag.
    last: bool,
}

kept!(Path {
    loops,
    register,
    count,
    kind,
    descriptors,
    last
});

impl Path {
    /// Whether the last packet is over.
    pub fn idle(&self) -> bool {
        self.loops == 0 && self.last
    }

    /// Takes data, in quadwords. Gives how many bytes it used: with `one`, it stops
    /// behind the end of a packet.
    pub fn take(&mut self, gs: &mut Gs, data: &[u8], one: bool) -> usize {
        let mut at = 0;
        while let Some(quad) = data.get(at..at + 16) {
            if self.loops == 0 {
                self.tag(gs, quad);
                at += 16;
                if self.loops == 0 && self.last && one {
                    return at;
                }
                continue;
            }
            match self.kind {
                0 => {
                    self.packed(gs, quad);
                    at += 16;
                }
                1 => {
                    for half in quad.as_chunks::<8>().0 {
                        if self.loops == 0 {
                            break;
                        }
                        let register = self.descriptor();
                        gs.write(register, long(half));
                        self.advance();
                    }
                    at += 16;
                }
                _ => {
                    let count = (self.loops as usize * 16).min(data.len() - at) & !15;
                    gs.receive(&data[at..at + count]);
                    self.loops -= count as u32 / 16;
                    at += count;
                }
            }
            if self.loops == 0 && self.last && one {
                return at;
            }
        }
        data.len()
    }

    fn tag(&mut self, gs: &mut Gs, quad: &[u8]) {
        let tag = long(quad);
        self.loops = tag as u32 & 0x7FFF;
        self.last = tag >> 15 & 1 != 0;
        self.kind = (tag >> 58) as u32 & 3;
        self.count = match (tag >> 60) as u32 {
            0 => 16,
            count => count,
        };
        self.register = 0;
        self.descriptors = long(&quad[8..]);
        if self.loops != 0 {
            gs.next_q = 1.0;
            if self.kind == 0 && tag >> 46 & 1 != 0 {
                gs.write(0, tag >> 47 & 0x7FF);
            }
        }
    }

    fn descriptor(&self) -> u8 {
        (self.descriptors >> (self.register * 4)) as u8 & 15
    }

    fn advance(&mut self) {
        self.register += 1;
        if self.register == self.count {
            self.register = 0;
            self.loops -= 1;
        }
    }

    fn packed(&mut self, gs: &mut Gs, quad: &[u8]) {
        let (low, high) = (long(quad), long(&quad[8..]));
        let descriptor = self.descriptor();
        self.advance();
        match descriptor {
            1 => {
                let colour = low & 0xFF
                    | (low >> 32 & 0xFF) << 8
                    | (high & 0xFF) << 16
                    | (high >> 32 & 0xFF) << 24;
                gs.write(1, colour | u64::from(gs.next_q.to_bits()) << 32);
            }
            2 => {
                gs.next_q = f32::from_bits(high as u32);
                gs.write(2, low);
            }
            3 => gs.write(3, low & 0x3FFF | (low >> 32 & 0x3FFF) << 16),
            4 | 5 => {
                let place = low & 0xFFFF | (low >> 32 & 0xFFFF) << 16;
                let silent = high >> 47 & 1 != 0;
                if descriptor == 4 {
                    let depth = high >> 4 & 0xFF_FFFF;
                    let fog = high >> 36 & 0xFF;
                    let register = if silent { 0x0C } else { 4 };
                    gs.write(register, place | depth << 32 | fog << 56);
                } else {
                    let register = if silent { 0x0D } else { 5 };
                    gs.write(register, place | high << 32);
                }
            }
            10 => gs.write(10, (high >> 36 & 0xFF) << 56),
            14 => gs.write(high as u8, low),
            15 => {}
            register => gs.write(register, low),
        }
    }
}

pub fn long(bytes: &[u8]) -> u64 {
    let mut eight = [0; 8];
    eight.copy_from_slice(&bytes[..8]);
    u64::from_le_bytes(eight)
}

/// The third path, which data from memory takes. It can be masked; then the data waits.
impl Console {
    pub fn third_path_waits(&self) -> bool {
        self.third_at < self.third.len()
    }

    fn third_path_masked(&self) -> bool {
        self.gif_masked || self.loose.gif_mode & 1 != 0
    }

    pub fn feed_third_path(&mut self, data: &[u8]) {
        if !self.third_path_waits() && !self.third_path_masked() {
            self.third_path.take(&mut self.gs, data, false);
            return self.look_at_screen();
        }
        if !self.third_path_waits() {
            self.third.clear();
            self.third_at = 0;
        }
        self.third.extend_from_slice(data);
        self.run_third_path();
    }

    /// `mskpath3`. Programs open the path for a moment to let one packet through.
    pub fn mask_third_path(&mut self, masked: bool) {
        let opens = self.gif_masked && !masked;
        self.gif_masked = masked;
        if opens && self.third_path_waits() && !self.third_path_masked() {
            let data = std::mem::take(&mut self.third);
            self.third_at += self
                .third_path
                .take(&mut self.gs, &data[self.third_at..], true);
            self.third = data;
            self.third_path_moved();
        }
    }

    /// Lets everything through that waits, if the path is open.
    pub fn run_third_path(&mut self) {
        if !self.third_path_waits() || self.third_path_masked() {
            return;
        }
        let data = std::mem::take(&mut self.third);
        self.third_path
            .take(&mut self.gs, &data[self.third_at..], false);
        self.third_at = data.len();
        self.third = data;
        self.third_path_moved();
    }

    fn third_path_moved(&mut self) {
        self.look_at_screen();
        if !self.third_path_waits() {
            self.release(GIF);
        }
    }

    pub fn reset_third_path(&mut self) {
        self.third_path = Path::default();
        self.third.clear();
        self.third_at = 0;
        self.release(GIF);
    }
}
