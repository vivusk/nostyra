//! The sound chip's effects processor: echoes, reverberation and filters.
//!
//! It runs one program of 128 steps for each sample. A step multiplies something by something
//! and adds something else. What comes out can go to its memories, to the speakers, and to a
//! ring in sound memory from which it is read again later.
//!
//! Section 8.1.1.8 of the system's manual says what the fields of a step do, but not which bits
//! they are. That follows from their sizes, and from the programs of games: they make sense
//! only like this.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::aica::{SoundRam, SOUND_RAM};

const STEPS: usize = 128;
/// Values from outside: 32 read from memory, 16 of the channels, 2 of a disc. There are places
/// for 64.
const INPUTS: usize = 64;
const FROM_CHANNELS: usize = 32;
pub const LANES: usize = 16;
/// Lanes for the two sides of a disc's music, behind those of the channels.
pub const FROM_DISC: usize = 2;

/// Offsets of registers: factors, addresses, and the program. Then the ends of its memories.
pub const FACTORS: u32 = 0x3000;
const ADDRESSES: u32 = 0x3200;
const PROGRAM: u32 = 0x3400;
pub const PROGRAM_END: u32 = 0x3C00;
pub const MEMORIES: u32 = 0x4000;
const INPUTS_AT: u32 = 0x4400;
const LANES_AT: u32 = 0x4500;
const RESULTS_AT: u32 = 0x4580;
pub const MEMORIES_END: u32 = 0x45C0;

/// What a step does. Bits of [`Step::does`].
mod does {
    pub const CALCULATE: u32 = 1;
    /// The first factor comes from outside.
    pub const TAKE_INPUT: u32 = 1 << 1;
    /// The second factor: the one that belongs to the step, or a register, or else the lower
    /// bits of one.
    pub const BY_FACTOR: u32 = 1 << 2;
    pub const BY_FRACTION: u32 = 1 << 3;
    pub const BY_UPPER: u32 = 1 << 4;
    /// What is added: nothing, or the last sum, or else a value of its own memory.
    pub const ADD_NOTHING: u32 = 1 << 5;
    pub const ADD_LAST: u32 = 1 << 6;
    pub const SUBTRACT: u32 = 1 << 7;
    /// Doubles the last sum, and lets it turn around where it is too large.
    pub const DOUBLE: u32 = 1 << 8;
    pub const WRAP: u32 = 1 << 9;
    /// Where the last sum goes.
    pub const KEEP: u32 = 1 << 10;
    pub const PUT_OUT: u32 = 1 << 11;
    pub const SET_FRACTION: u32 = 1 << 12;
    pub const SET_ADDRESS: u32 = 1 << 13;
    /// Both are set for reading between two values.
    pub const IS_BETWEEN: u32 = 1 << 14;
    pub const SET_FACTOR: u32 = 1 << 15;
    pub const ARRIVE: u32 = 1 << 16;
    /// Anything of what the sum can do.
    pub const USE_LAST: u32 = KEEP | PUT_OUT | WRITE | SET_FRACTION | SET_ADDRESS;
    pub const USE_MEMORY: u32 = READ | WRITE;
    pub const READ: u32 = 1 << 18;
    pub const WRITE: u32 = 1 << 19;
    pub const IS_PLAIN: u32 = 1 << 20;
    pub const IS_TABLE: u32 = 1 << 21;
    pub const ADD_ADDRESS: u32 = 1 << 22;
    /// What was read two steps before is there.
    pub const LAND: u32 = 1 << 23;
}

#[derive(Clone, Copy, Default)]
struct Step {
    does: u32,
    from: u8,
    to: u8,
    input: u8,
    arrives_at: u8,
    result: u8,
    factor: i16,
    address: u32,
}

pub struct Dsp {
    /// Its own memory, 24 bits each. All addresses in it move by one with each sample.
    kept: [i32; STEPS],
    /// 24 bits each, too.
    inputs: [i32; INPUTS],
    pub results: [i16; LANES],
    /// The sum of the last step, 26 bits.
    sum: i32,
    fraction: i32,
    factor: i32,
    address: i32,
    /// A value from memory needs two steps.
    coming: i32,
    arrived: i32,
    /// Counts down with each sample.
    count: u32,

    // Not part of a state: it follows from the registers.
    steps: Vec<Step>,
    pub has_new_program: bool,
    ring_at: usize,
    ring_mask: u32,
    /// How much of sound memory it uses, from the start of the ring.
    pub uses: std::ops::Range<usize>,
    pub writes: bool,
}

impl StateItem for Dsp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for value in self.kept.iter_mut().chain(&mut self.inputs) {
            codec.item(value);
        }
        codec.item(&mut self.results);
        for value in [
            &mut self.sum,
            &mut self.fraction,
            &mut self.factor,
            &mut self.address,
            &mut self.coming,
            &mut self.arrived,
        ] {
            codec.item(value);
        }
        codec.item(&mut self.count);
        if codec.is_loading() {
            // Numbers that it cannot hold would overflow later.
            for value in self.kept.iter_mut().chain(&mut self.inputs) {
                *value = signed(*value, 24);
            }
            self.sum = signed(self.sum, 26);
            self.fraction = signed(self.fraction, 13);
            self.factor = signed(self.factor, 20);
            self.address = signed(self.address, 12);
            self.coming = signed(self.coming, 24);
            self.arrived = signed(self.arrived, 24);
            self.has_new_program = true;
        }
    }
}

#[inline(always)]
fn signed(value: i32, bits: u32) -> i32 {
    value << (32 - bits) >> (32 - bits)
}

/// Memory has 16 bits for a value of 24: the sign, how many bits after it only repeat it, and
/// 11 of those that come then.
fn to_short(value: i32) -> u16 {
    let repeats = ((value ^ value >> 31).leading_zeros() - 9).min(12);
    // The first bit that differs from the sign is not written, as it is known.
    let bits = value << repeats.min(11) >> 11;
    let sign = (value >> 31 & 1) as u16;
    sign << 15 | (repeats as u16) << 11 | bits as u16 & 0x7FF
}

#[inline(always)]
fn from_short(short: u16) -> i32 {
    let repeats = u32::from(short >> 11 & 15);
    let sign = i32::from(short as i16) >> 31;
    let bits = i32::from(short & 0x7FF);
    if repeats < 12 {
        let first = !sign & 1;
        (sign << 23 | first << 22 | bits << 11) >> repeats
    } else {
        sign << 11 | bits
    }
}

impl Dsp {
    pub fn new() -> Self {
        Self {
            kept: [0; STEPS],
            inputs: [0; INPUTS],
            results: [0; LANES],
            sum: 0,
            fraction: 0,
            factor: 0,
            address: 0,
            coming: 0,
            arrived: 0,
            count: 0,
            steps: Vec::new(),
            has_new_program: true,
            ring_at: 0,
            ring_mask: 0,
            uses: 0..0,
            writes: false,
        }
    }

    /// Reads one of its memories.
    pub fn read(&self, offset: u32) -> u16 {
        let i = (offset / 4) as usize;
        let half = |value: i32, low: u32| {
            let value = if i & 1 == 0 {
                value & ((1 << low) - 1)
            } else {
                value >> low
            };
            value as u16
        };
        match offset {
            MEMORIES..INPUTS_AT => half(self.kept[i / 2 % STEPS], 8),
            INPUTS_AT..LANES_AT => half(self.inputs[i / 2 % 32], 8),
            LANES_AT..RESULTS_AT => half(self.inputs[FROM_CHANNELS + i / 2 % LANES] >> 4, 4),
            _ => self.results[i % LANES] as u16,
        }
    }

    /// Writes to one of its memories. The lower bits of a value wait until the upper ones come.
    pub fn write(&mut self, offset: u32, value: u16, before: u16) {
        let i = (offset / 4) as usize;
        let whole = i32::from(value as i16) << 8 | i32::from(before & 0xFF);
        match offset {
            RESULTS_AT.. => self.results[i % LANES] = value as i16,
            // What comes from the channels is always written over.
            LANES_AT.. => {}
            _ if i & 1 == 0 => {}
            INPUTS_AT.. => self.inputs[i / 2 % 32] = whole,
            _ => self.kept[i / 2 % STEPS] = whole,
        }
    }

    /// Nothing comes from the disc any more.
    pub fn silence_disc(&mut self) {
        self.inputs[FROM_CHANNELS + LANES..][..FROM_DISC].fill(0);
    }

    pub fn is_idle(&self) -> bool {
        self.steps.is_empty()
    }

    /// Gets the program ready. `registers` are all of the chip, `ring` the one for the ring.
    pub fn prepare(&mut self, registers: &[u16], ring: u16) {
        self.has_new_program = false;
        self.steps.clear();
        let register = |offset: u32| registers[offset as usize / 4];
        let program = &registers[PROGRAM as usize / 4..PROGRAM_END as usize / 4];
        let Some(last) = program.iter().rposition(|&word| word != 0) else {
            (self.uses, self.writes) = (0..0, false);
            return;
        };
        // The last step of all counts, if the first one goes on with its sum.
        let has_all = program
            .first_chunk()
            .is_some_and(|words| Step::new(words, 0, false).needs_sum());
        let count = if has_all { STEPS } else { last / 4 + 1 };
        for (i, words) in program.as_chunks::<4>().0[..count].iter().enumerate() {
            let factor = register(FACTORS + 4 * i as u32) as i16 >> 3;
            let mut step = Step::new(words, factor, i % 2 == 1);
            step.address = register(ADDRESSES + 4 * u32::from(words[3] >> 9 & 63)).into();
            step.address += u32::from(words[3] >> 7 & 1);
            self.steps.push(step);
        }
        for i in 0..count {
            if self.steps[i].does & does::READ != 0 {
                let lands_at = if count < STEPS {
                    i + 2
                } else {
                    (i + 2) % STEPS
                };
                let lands_at = if lands_at < count { lands_at } else { 0 };
                self.steps[lands_at].does |= does::LAND;
            }
            // Many steps only pass on what the one before has calculated.
            if !self.steps[i].needs_sum() {
                self.steps[(i + count - 1) % count].does &= !does::CALCULATE;
            }
        }
        self.steps.retain(Step::does_something);
        self.ring_at = (usize::from(ring & 0xFFF) << 11) % SOUND_RAM;
        self.ring_mask = (0x2000 << (ring >> 13 & 3)) - 1;
        let users = self
            .steps
            .iter()
            .filter(|step| step.does & does::USE_MEMORY != 0);
        let sizes = users.map(|step| match step.does & does::IS_TABLE {
            0 => 2 * (self.ring_mask as usize + 1),
            _ => 0x2_0000,
        });
        self.uses = self.ring_at..self.ring_at + sizes.max().unwrap_or(0);
        let is_writer = |step: &Step| step.does & does::WRITE != 0;
        self.writes = self.steps.iter().any(is_writer);
    }

    /// Calculates samples, and adds the results to them as loud as each comes back. Each lane
    /// has as many samples, one lane after the other. Those of a disc can be left out.
    pub fn run(
        &mut self,
        lanes: &[i32],
        returns: &[(usize, [i32; 2])],
        out: &mut [[i32; 2]],
        ram: &mut SoundRam,
    ) {
        let samples = out.len();
        let steps = std::mem::take(&mut self.steps);
        // Kept here while it runs, as each step waits for the sum of the last one.
        let (mut sum, mut coming, mut arrived) = (self.sum, self.coming, self.arrived);
        for (at, [left, right]) in out.iter_mut().enumerate() {
            let from_channels = &mut self.inputs[FROM_CHANNELS..];
            for (input, lane) in from_channels.iter_mut().zip(lanes.chunks_exact(samples)) {
                // 20 bits, and nothing keeps them from turning around.
                *input = signed(lane[at] << 4, 24);
            }
            let ring = self.count & self.ring_mask;
            let turn = self.count as usize;
            for step in &steps {
                let does = step.does;
                let is = |what: u32| does & what != 0;
                let input = self.inputs[usize::from(step.input) % INPUTS];
                let kept = self.kept[(usize::from(step.from) + turn) % STEPS];
                let last = sum;
                if is(does::CALCULATE) {
                    let value = if is(does::TAKE_INPUT) { input } else { kept };
                    let factor = if is(does::BY_FACTOR) {
                        i32::from(step.factor)
                    } else {
                        self.other_factor(does)
                    };
                    let product = ((i64::from(value) * i64::from(factor)) >> 12) as i32;
                    let other = if is(does::ADD_LAST) { last } else { kept };
                    let other = if is(does::ADD_NOTHING) { 0 } else { other };
                    let other = if is(does::SUBTRACT) { -other } else { other };
                    sum = signed(product + other, 26);
                }
                if is(does::LAND) {
                    arrived = coming;
                }
                if is(does::ARRIVE) {
                    self.inputs[usize::from(step.arrives_at) % INPUTS] = arrived;
                }
                if is(does::READ) {
                    let place = self.place(step, ring);
                    let short = u16::from_le_bytes([ram.0[place], ram.0[place + 1]]);
                    coming = if is(does::IS_PLAIN) {
                        i32::from(short as i16) << 8
                    } else {
                        from_short(short)
                    };
                }
                if is(does::USE_LAST) {
                    let value = last << u32::from(is(does::DOUBLE));
                    let value = if is(does::WRAP) {
                        signed(value, 24)
                    } else {
                        value.clamp(-0x80_0000, 0x7F_FFFF)
                    };
                    if is(does::KEEP) {
                        self.kept[(usize::from(step.to) + turn) % STEPS] = value;
                    }
                    if is(does::PUT_OUT) {
                        self.results[usize::from(step.result) % LANES] = (value >> 8) as i16;
                    }
                    if is(does::WRITE) {
                        let place = self.place(step, ring);
                        let short = if is(does::IS_PLAIN) {
                            (value >> 8) as u16
                        } else {
                            to_short(value)
                        };
                        ram.0[place..place + 2].copy_from_slice(&short.to_le_bytes());
                    }
                    if is(does::SET_FRACTION | does::SET_ADDRESS) {
                        self.set_by_sum(does, value);
                    }
                }
                if is(does::SET_FACTOR | does::SET_ADDRESS) {
                    self.set_by_input(does, input);
                }
            }
            self.count = self.count.wrapping_sub(1);
            for &(i, gains) in returns {
                let result = i32::from(self.results[i % LANES]);
                *left += (result * gains[0]) >> 16;
                *right += (result * gains[1]) >> 16;
            }
        }
        (self.sum, self.coming, self.arrived) = (sum, coming, arrived);
        self.steps = steps;
    }

    fn other_factor(&self, does: u32) -> i32 {
        if does & does::BY_FRACTION != 0 {
            self.fraction
        } else if does & does::BY_UPPER != 0 {
            self.factor >> 7
        } else {
            self.factor & 0xFFF
        }
    }

    fn set_by_sum(&mut self, does: u32, value: i32) {
        let is_between = does & does::IS_BETWEEN != 0;
        if does & does::SET_FRACTION != 0 {
            self.fraction = if is_between {
                value & 0xFFF
            } else {
                value >> 11
            };
        }
        if does & does::SET_ADDRESS != 0 && is_between {
            self.address = value >> 12;
        }
    }

    fn set_by_input(&mut self, does: u32, input: i32) {
        if does & does::SET_FACTOR != 0 {
            self.factor = input >> 4;
        }
        if does & (does::SET_ADDRESS | does::IS_BETWEEN) == does::SET_ADDRESS {
            // The manual repeats the sign up to bit 11, so this can go back, too.
            self.address = input >> 16;
        }
    }

    /// Where a step reads or writes in sound memory.
    #[inline(always)]
    fn place(&self, step: &Step, ring: u32) -> usize {
        let mut place = step.address;
        if step.does & does::ADD_ADDRESS != 0 {
            place = place.wrapping_add(self.address as u32);
        }
        let place = if step.does & does::IS_TABLE != 0 {
            place & 0xFFFF
        } else {
            place.wrapping_add(ring) & self.ring_mask
        };
        (self.ring_at + 2 * place as usize) & (SOUND_RAM - 2)
    }
}

impl Step {
    fn new(words: &[u16; 4], factor: i16, may_use_memory: bool) -> Self {
        let bit = |word: usize, at: u32| words[word] >> at & 1 != 0;
        let field = |word: usize, at: u32, bits: u32| (words[word] >> at) as u8 & ((1 << bits) - 1);
        let second = field(1, 13, 2);
        let shift = field(2, 4, 2);
        let is_between = shift == 3;
        let uses_memory = may_use_memory && (bit(2, 13) || bit(2, 14));
        let flags = [
            (does::CALCULATE, true),
            (does::TAKE_INPUT, bit(1, 15)),
            (does::BY_FACTOR, second == 1),
            (does::BY_FRACTION, second == 0),
            (does::BY_UPPER, second == 2),
            (does::ADD_NOTHING, bit(2, 1)),
            (does::ADD_LAST, bit(2, 0)),
            (does::SUBTRACT, bit(2, 2)),
            (does::DOUBLE, shift == 1 || shift == 2),
            (does::WRAP, shift >= 2),
            (does::KEEP, bit(0, 8)),
            (does::PUT_OUT, bit(2, 12)),
            (does::SET_FRACTION, bit(2, 6)),
            (does::SET_ADDRESS, bit(2, 7)),
            (does::IS_BETWEEN, is_between),
            (does::SET_FACTOR, bit(2, 3)),
            (does::ARRIVE, bit(1, 6)),
            (does::READ, uses_memory && bit(2, 13)),
            (does::WRITE, uses_memory && bit(2, 14)),
            (does::IS_PLAIN, bit(3, 15)),
            (does::IS_TABLE, bit(2, 15)),
            (does::ADD_ADDRESS, bit(3, 8)),
        ];
        Self {
            does: flags
                .iter()
                .fold(0, |all, &(what, is)| if is { all | what } else { all }),
            from: field(0, 9, 7),
            to: field(0, 1, 7),
            input: field(1, 7, 6),
            arrives_at: field(1, 1, 5),
            result: field(2, 8, 4),
            factor,
            address: 0,
        }
    }

    /// Whether anything looks at the sum of the step before.
    fn needs_sum(&self) -> bool {
        let does = self.does;
        let adds_it = does & does::ADD_LAST != 0 && does & does::ADD_NOTHING == 0;
        let is_address = does & does::SET_ADDRESS != 0 && does & does::IS_BETWEEN != 0;
        let goes = does::KEEP | does::PUT_OUT | does::SET_FRACTION | does::WRITE;
        adds_it || is_address || does & goes != 0
    }

    fn does_something(&self) -> bool {
        const WORK: u32 = does::CALCULATE
            | does::KEEP
            | does::PUT_OUT
            | does::SET_FRACTION
            | does::SET_ADDRESS
            | does::SET_FACTOR
            | does::LAND
            | does::ARRIVE
            | does::USE_MEMORY;
        self.does & WORK != 0
    }
}

#[cfg(test)]
#[path = "dsp_tests.rs"]
mod tests;
