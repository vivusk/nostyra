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

/// Contexts are kept as state * 2 + the likely bit. For each: its code and the contexts that
/// follow a run without and with a wrong prediction.
const STEPS: [[u8; 3]; 66] = {
    let mut steps = [[0; 3]; 66];
    let mut context = 0;
    while context < 66 {
        let state = &STATES[context / 2];
        let likely = context as u8 & 1;
        // The two weakest states change their mind about the likely bit.
        let flipped = if context < 4 { likely ^ 1 } else { likely };
        steps[context] = [
            state.code,
            state.after_run * 2 + likely,
            state.after_miss * 2 + flipped,
        ];
        context += 1;
    }
    steps
};

/// The run in progress of one Golomb code, shared by all contexts using that code.
#[derive(Clone, Copy, Default)]
struct Run {
    /// Bits still to come from it.
    left: u8,
    /// Its last bit is not the likely one.
    miss: bool,
}

/// Compressed input, read ahead by a few bytes.
struct Input {
    address: u32,
    /// Unread bits, the first one on top.
    bits: u64,
    count: u32,
}

impl Input {
    #[inline(always)]
    fn take(&mut self, count: u32) {
        self.bits <<= count;
        self.count -= count;
    }

    #[cold]
    fn refill(&mut self, map: &MemoryMap) {
        while self.count <= 56 {
            self.bits |= u64::from(map.peek(self.address)) << (56 - self.count);
            self.address = self.address.wrapping_add(1) & 0xFF_FFFF;
            self.count += 8;
        }
    }

    /// Reads the next run of a code: a 0 is a full run, a 1 is followed by its length.
    #[inline(always)]
    fn read_run(&mut self, map: &MemoryMap, code: u32) -> Run {
        if self.count < 8 {
            self.refill(map);
        }
        let top = (self.bits >> 56) as u8;
        if top & 0x80 == 0 {
            self.take(1);
            return Run {
                left: 1 << code,
                miss: false,
            };
        }
        self.take(1 + code);
        // The missing length is stored least significant bit first.
        let shortfall = (top << 1).reverse_bits() & ((1 << code) - 1) as u8;
        Run {
            left: ((1u32 << code) as u8).wrapping_sub(shortfall),
            miss: true,
        }
    }
}

pub struct Decoder {
    input: Input,
    layout: u8,
    /// Which earlier bits form the context.
    context_mask: u16,
    runs: [Run; 8],
    contexts: [u8; 32],
    /// Earlier bits of each bitplane, latest in bit 0.
    history: [u16; 8],
    bit_number: u32,
    /// Second byte of the pair of bitplanes decoded together.
    pending: Option<u8>,
}

impl Decoder {
    pub fn new(map: &MemoryMap, address: u32) -> Self {
        let header = map.peek(address);
        let mut input = Input {
            address,
            bits: 0,
            count: 0,
        };
        input.refill(map);
        input.take(4);
        Self {
            input,
            layout: header >> 6,
            context_mask: [0x1C1, 0x181, 0x0C1, 0x183][usize::from(header >> 4 & 3)],
            runs: [Run::default(); 8],
            contexts: [0; 32],
            history: [0; 8],
            bit_number: 0,
            pending: None,
        }
    }

    /// Address of the next byte to read; a few before it may not be used yet.
    pub fn address(&self) -> u32 {
        self.input.address
    }

    /// Decodes one bit of a plane, of which `history` holds the earlier ones, into it.
    #[inline(always)]
    fn decode_bit(&mut self, map: &MemoryMap, plane: usize, history: &mut u16) {
        let seen = *history & self.context_mask;
        // Packs bits 0, 1 and 6-8 of the history: bit 1 and bit 6 are never both used.
        let index = usize::from((plane as u16 & 1) << 4 | seen >> 5 & 0xE | seen & 3);
        let context = self.contexts[index];
        let [code, after_run, after_miss] = STEPS[usize::from(context)];
        let run = &mut self.runs[usize::from(code & 7)];
        if run.left == 0 {
            *run = self.input.read_run(map, u32::from(code & 7));
        }
        run.left -= 1;
        let mut bit = context & 1;
        if run.left == 0 {
            bit ^= u8::from(run.miss);
            self.contexts[index] = if run.miss { after_miss } else { after_run };
        }
        *history = *history << 1 | u16::from(bit);
    }

    /// The next decompressed byte.
    pub fn next(&mut self, map: &MemoryMap) -> u8 {
        if self.layout == 3 {
            // Mode 7: each byte has one bit of all eight planes.
            return (0..8).fold(0, |byte, plane| {
                let mut history = self.history[plane];
                self.decode_bit(map, plane, &mut history);
                self.history[plane] = history;
                byte | (history as u8 & 1) << plane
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
        let [mut first, mut second] = [self.history[pair], self.history[pair + 1]];
        for _ in 0..8 {
            self.decode_bit(map, 0, &mut first);
            self.decode_bit(map, 1, &mut second);
        }
        (self.history[pair], self.history[pair + 1]) = (first, second);
        self.pending = Some(second as u8);
        first as u8
    }
}
