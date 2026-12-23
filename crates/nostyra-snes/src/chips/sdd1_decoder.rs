//! The S-DD1's adaptive run-length decoder.
//!
//! Every output bit is predicted from a few earlier bits of the same bitplane. Runs of
//! right predictions are stored as Golomb codes; each context moves through a table of
//! code lengths as its predictions turn out good or bad. Follows Andreas Naive's
//! description of the algorithm.

use crate::memory_map::MemoryMap;

/// A state of a context: the Golomb code it uses and the states that follow a run without
/// and with a wrong prediction.
struct State {
    code: u8,
    after_run: u8,
    after_miss: u8,
}

const fn state(code: u8, after_run: u8, after_miss: u8) -> State {
    State {
        code,
        after_run,
        after_miss,
    }
}

#[rustfmt::skip]
const STATES: [State; 33] = [
    state(0, 25, 25), state(0, 2, 1), state(0, 3, 1), state(0, 4, 2), state(0, 5, 3),
    state(1, 6, 4), state(1, 7, 5), state(1, 8, 6), state(1, 9, 7),
    state(2, 10, 8), state(2, 11, 9), state(2, 12, 10), state(2, 13, 11),
    state(3, 14, 12), state(3, 15, 13), state(3, 16, 14), state(3, 17, 15),
    state(4, 18, 16), state(4, 19, 17), state(5, 20, 18), state(5, 21, 19),
    state(6, 22, 20), state(6, 23, 21), state(7, 24, 22), state(7, 24, 23),
    // Reached only from the start: adapts quickly.
    state(0, 26, 1), state(1, 27, 2), state(2, 28, 4), state(3, 29, 8), state(4, 30, 12),
    state(5, 31, 16), state(6, 32, 18), state(7, 24, 22),
];

/// The run in progress of one Golomb code, shared by all contexts using that code.
#[derive(Clone, Copy, Default)]
struct Run {
    hits: u8,
    miss: bool,
}

#[derive(Clone, Copy, Default)]
struct Context {
    state: u8,
    likely: bool,
}

pub struct Decoder {
    address: u32,
    /// Unread input, first bit on top.
    bits: u32,
    bit_count: u32,
    layout: u8,
    /// Which earlier bits form the context.
    context_mask: u16,
    runs: [Run; 8],
    contexts: [Context; 32],
    /// Earlier bits of each bitplane, latest in bit 0.
    history: [u16; 8],
    bit_number: u32,
    /// Second byte of the pair of bitplanes decoded together.
    pending: Option<u8>,
}

impl Decoder {
    pub fn new(map: &MemoryMap, address: u32) -> Self {
        let header = map.peek(address);
        let mut decoder = Self {
            address,
            bits: 0,
            bit_count: 0,
            layout: header >> 6,
            context_mask: [0x1C1, 0x181, 0x0C1, 0x183][usize::from(header >> 4 & 3)],
            runs: [Run::default(); 8],
            contexts: [Context::default(); 32],
            history: [0; 8],
            bit_number: 0,
            pending: None,
        };
        decoder.refill(map);
        decoder.take(4);
        decoder
    }

    #[inline(always)]
    fn refill(&mut self, map: &MemoryMap) {
        while self.bit_count <= 24 {
            self.bits |= u32::from(map.peek(self.address)) << (24 - self.bit_count);
            self.address = self.address.wrapping_add(1) & 0xFF_FFFF;
            self.bit_count += 8;
        }
    }

    #[inline(always)]
    fn take(&mut self, count: u32) -> u32 {
        let value = (u64::from(self.bits) >> (32 - count)) as u32;
        self.bits = (u64::from(self.bits) << count) as u32;
        self.bit_count -= count;
        value
    }

    /// Reads the next run of a code: a 0 is a full run, a 1 is followed by its length.
    fn read_run(&mut self, map: &MemoryMap, code: u8) -> Run {
        self.refill(map);
        if self.take(1) == 0 {
            return Run {
                hits: 1 << code,
                miss: false,
            };
        }
        // The missing length is stored least significant bit first.
        let shortfall = (self.take(u32::from(code)) as u8).reverse_bits() >> 1 >> (7 - code);
        Run {
            hits: (1 << code) - 1 - shortfall,
            miss: true,
        }
    }

    fn decode_bit(&mut self, map: &MemoryMap, plane: usize) -> bool {
        let history = self.history[plane];
        let seen = history & self.context_mask;
        // Packs bits 0, 1 and 6-8 of the history: bit 1 and bit 6 are never both used.
        let index = usize::from((plane as u16 & 1) << 4 | seen >> 5 & 0xE | seen & 1 | (seen & 2));
        let context = self.contexts[index];
        let state = &STATES[usize::from(context.state)];
        let code = usize::from(state.code);
        if self.runs[code].hits == 0 && !self.runs[code].miss {
            self.runs[code] = self.read_run(map, state.code);
        }
        let run = &mut self.runs[code];
        let missed = run.hits == 0;
        if missed {
            run.miss = false;
        } else {
            run.hits -= 1;
        }
        let context = &mut self.contexts[index];
        let bit = context.likely ^ missed;
        if run.hits == 0 && !run.miss {
            if missed && context.state < 2 {
                context.likely = !context.likely;
            }
            context.state = if missed {
                state.after_miss
            } else {
                state.after_run
            };
        }
        self.history[plane] = history << 1 | u16::from(bit);
        bit
    }

    /// The next decompressed byte.
    pub fn next(&mut self, map: &MemoryMap) -> u8 {
        if self.layout == 3 {
            // Mode 7: each byte has one bit of all eight planes.
            return (0..8).fold(0, |byte, plane| {
                byte | u8::from(self.decode_bit(map, plane)) << plane
            });
        }
        if let Some(byte) = self.pending.take() {
            return byte;
        }
        // Tile rows: two planes at a time, their bits interleaved. A tile's later plane
        // pairs follow after eight rows.
        let pairs = [1, 4, 2][usize::from(self.layout)];
        let pair = (self.bit_number >> 7) as usize % pairs * 2;
        self.bit_number = self.bit_number.wrapping_add(16);
        let mut bytes = [0u8; 2];
        for _ in 0..8 {
            for (plane, byte) in bytes.iter_mut().enumerate() {
                *byte = *byte << 1 | u8::from(self.decode_bit(map, pair + plane));
            }
        }
        self.pending = Some(bytes[1]);
        bytes[0]
    }
}
