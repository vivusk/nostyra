//! The DSP-3's decompressor: a Shannon-Fano coded stream of literals and copy commands.

use crate::state_codec::state_fields;

const MAX_SYMBOLS: usize = 512;
/// Marks a copy command in the output; its low byte is the length.
const COPY: u16 = 0x8000;

const SYMBOLS: u8 = 0;
const TREE: u8 = 1;
const DATA: u8 = 2;
/// The distance that follows a copy command.
const DISTANCE: u8 = 3;

pub struct Decoder {
    stage: u8,
    /// Unread bits of the stream, the oldest at the top of the lowest `held` bits.
    bits: u64,
    held: u8,
    symbols: [u16; MAX_SYMBOLS],
    known: u16,
    wanted: u16,
    symbol: u16,
    /// Bits that choose a branch, then for every branch the bits that choose its leaf and
    /// the first symbol.
    branch_bits: u8,
    leaf_bits: [u8; 8],
    first_leaf: [u16; 8],
    /// Outputs still to come.
    remaining: u16,
}

state_fields!(Decoder: stage, bits, held, symbols, known, wanted, symbol, branch_bits, leaf_bits,
    first_leaf, remaining);

/// Takes bits off the front; a step that runs out starts over with the next word.
struct Reader {
    bits: u64,
    held: u8,
}

impl Reader {
    fn take(&mut self, count: u8) -> Option<u16> {
        self.held = self.held.checked_sub(count)?;
        Some((self.bits >> self.held & ((1 << count) - 1)) as u16)
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            stage: SYMBOLS,
            bits: 0,
            held: 0,
            symbols: [0; MAX_SYMBOLS],
            known: 0,
            wanted: 0,
            symbol: 0,
            branch_bits: 0,
            leaf_bits: [0; 8],
            first_leaf: [0; 8],
            remaining: 0,
        }
    }

    pub fn start(&mut self, symbols: u16, outputs: u16) {
        (self.stage, self.held, self.known, self.symbol) = (SYMBOLS, 0, 0, 0);
        self.wanted = symbols;
        self.remaining = outputs;
    }

    pub fn finished(&self) -> bool {
        self.remaining == 0
    }

    pub fn feed(&mut self, word: u16) {
        self.bits = self.bits << 16 | u64::from(word);
        // A step takes at most 25 bits, so more than 32 never wait here.
        self.held = (self.held + 16).min(48);
    }

    /// The next output word; `None` until more of the stream arrives.
    pub fn next(&mut self) -> Option<u16> {
        loop {
            let mut reader = Reader {
                bits: self.bits,
                // Never more than two words and a rest, whatever a save state says.
                held: self.held.min(48),
            };
            let output = self.step(&mut reader)?;
            self.held = reader.held;
            if output.is_some() {
                self.remaining = self.remaining.saturating_sub(1);
                return output;
            }
        }
    }

    /// One indivisible part of the stream. The outer `None` means it is not complete yet.
    fn step(&mut self, reader: &mut Reader) -> Option<Option<u16>> {
        match self.stage {
            SYMBOLS if self.known < self.wanted => {
                self.symbol = match reader.take(2)? {
                    0 => reader.take(9)?,
                    1 => self.symbol + 1,
                    2 => self.symbol + 2 + reader.take(1)?,
                    _ => self.symbol + 4 + reader.take(4)?,
                } & 0x1FF;
                self.symbols[usize::from(self.known) % MAX_SYMBOLS] = self.symbol;
                self.known += 1;
                Some(None)
            }
            SYMBOLS | TREE => {
                self.stage = TREE;
                let branch_bits = 2 + reader.take(1)? as u8;
                let mut leaf_bits = [0; 8];
                let mut first_leaf = [0u16; 8];
                let mut first = 0;
                for branch in 0..1 << branch_bits {
                    leaf_bits[branch] = reader.take(3)? as u8 + 1;
                    first_leaf[branch] = first;
                    first += 1 << leaf_bits[branch];
                }
                self.branch_bits = branch_bits;
                (self.leaf_bits, self.first_leaf) = (leaf_bits, first_leaf);
                self.stage = DATA;
                Some(None)
            }
            DATA => {
                let branch = usize::from(reader.take(self.branch_bits & 3)?) & 7;
                let leaf =
                    self.first_leaf[branch].wrapping_add(reader.take(self.leaf_bits[branch] & 15)?);
                let symbol = self.symbols[usize::from(leaf) % MAX_SYMBOLS];
                Some(Some(if symbol & 0x100 != 0 {
                    self.stage = DISTANCE;
                    // The distance belongs to the same output.
                    self.remaining += 1;
                    COPY | ((symbol & 0xFF) + 2)
                } else {
                    symbol
                }))
            }
            _ => {
                let size = if reader.take(1)? != 0 { 12 } else { 8 };
                let distance = reader.take(size)?;
                self.stage = DATA;
                Some(Some(distance))
            }
        }
    }
}
