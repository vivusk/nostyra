//! Checksums of data that programs ask the system for: MD5 (RFC 1321) and SHA-1 (RFC 3174).

use super::errors;
use crate::console::Console;

const BLOCK: usize = 64;

#[rustfmt::skip]
const MD5_WORDS: [u32; 64] = [
    0xD76A_A478, 0xE8C7_B756, 0x2420_70DB, 0xC1BD_CEEE, 0xF57C_0FAF, 0x4787_C62A, 0xA830_4613, 0xFD46_9501,
    0x6980_98D8, 0x8B44_F7AF, 0xFFFF_5BB1, 0x895C_D7BE, 0x6B90_1122, 0xFD98_7193, 0xA679_438E, 0x49B4_0821,
    0xF61E_2562, 0xC040_B340, 0x265E_5A51, 0xE9B6_C7AA, 0xD62F_105D, 0x0244_1453, 0xD8A1_E681, 0xE7D3_FBC8,
    0x21E1_CDE6, 0xC337_07D6, 0xF4D5_0D87, 0x455A_14ED, 0xA9E3_E905, 0xFCEF_A3F8, 0x676F_02D9, 0x8D2A_4C8A,
    0xFFFA_3942, 0x8771_F681, 0x6D9D_6122, 0xFDE5_380C, 0xA4BE_EA44, 0x4BDE_CFA9, 0xF6BB_4B60, 0xBEBF_BC70,
    0x289B_7EC6, 0xEAA1_27FA, 0xD4EF_3085, 0x0488_1D05, 0xD9D4_D039, 0xE6DB_99E5, 0x1FA2_7CF8, 0xC4AC_5665,
    0xF429_2244, 0x432A_FF97, 0xAB94_23A7, 0xFC93_A039, 0x655B_59C3, 0x8F0C_CC92, 0xFFEF_F47D, 0x8584_5DD1,
    0x6FA8_7E4F, 0xFE2C_E6E0, 0xA301_4314, 0x4E08_11A1, 0xF753_7E82, 0xBD3A_F235, 0x2AD7_D2BB, 0xEB86_D391,
];
const MD5_TURNS: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];

const START: [u32; 5] = [
    0x6745_2301,
    0xEFCD_AB89,
    0x98BA_DCFE,
    0x1032_5476,
    0xC3D2_E1F0,
];

fn md5_block(state: &mut [u32], block: &[u8]) {
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*bytes);
    }
    let [mut a, mut b, mut c, mut d] = [state[0], state[1], state[2], state[3]];
    for i in 0..64 {
        let (mix, word) = match i / 16 {
            0 => (b & c | !b & d, i),
            1 => (d & b | !d & c, 5 * i + 1),
            2 => (b ^ c ^ d, 3 * i + 5),
            _ => (c ^ (b | !d), 7 * i),
        };
        let sum = a
            .wrapping_add(mix)
            .wrapping_add(MD5_WORDS[i])
            .wrapping_add(words[word % 16]);
        let turned = sum.rotate_left(MD5_TURNS[i / 16][i % 4]);
        (a, d, c, b) = (d, c, b, b.wrapping_add(turned));
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d]) {
        *old = old.wrapping_add(new);
    }
}

fn sha1_block(state: &mut [u32], block: &[u8]) {
    let mut words = [0; 80];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for i in 16..80 {
        let mix = words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16];
        words[i] = u32::rotate_left(mix, 1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = [state[0], state[1], state[2], state[3], state[4]];
    for (i, word) in words.into_iter().enumerate() {
        let (mix, more) = match i / 20 {
            0 => (b & c | !b & d, 0x5A82_7999),
            1 => (b ^ c ^ d, 0x6ED9_EBA1),
            2 => (b & c | b & d | c & d, 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6_u32),
        };
        let sum = a
            .rotate_left(5)
            .wrapping_add(mix)
            .wrapping_add(e)
            .wrapping_add(word)
            .wrapping_add(more);
        (e, d, c, b, a) = (d, c, b.rotate_left(30), a, sum);
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e]) {
        *old = old.wrapping_add(new);
    }
}

/// The two of them, and where their contexts have what (`psputils.h`).
struct Digest {
    words: usize,
    block: fn(&mut [u32], &[u8]),
    is_big: bool,
    /// Bytes that wait for more, two of them, and then the length of all.
    waiting: u32,
    length: u32,
    buffer: u32,
}

const MD5: Digest = Digest {
    words: 4,
    block: md5_block,
    is_big: false,
    waiting: 20,
    length: 24,
    buffer: 32,
};

const SHA1: Digest = Digest {
    words: 5,
    block: sha1_block,
    is_big: true,
    waiting: 20,
    length: 24,
    buffer: 32,
};

impl Digest {
    /// Takes in whole blocks. What is left over comes back.
    fn update<'a>(&self, state: &mut [u32], data: &'a [u8]) -> &'a [u8] {
        let (blocks, rest) = data.as_chunks::<BLOCK>();
        for block in blocks {
            (self.block)(state, block);
        }
        rest
    }

    fn finish(&self, state: &mut [u32], rest: &[u8], length: u64) -> Vec<u8> {
        let mut end = rest.to_vec();
        end.push(0x80);
        while end.len() % BLOCK != BLOCK - 8 {
            end.push(0);
        }
        let bits = length.wrapping_mul(8);
        if self.is_big {
            end.extend(bits.to_be_bytes());
        } else {
            end.extend(bits.to_le_bytes());
        }
        self.update(state, &end);
        let words = state[..self.words].iter();
        if self.is_big {
            words.flat_map(|word| word.to_be_bytes()).collect()
        } else {
            words.flat_map(|word| word.to_le_bytes()).collect()
        }
    }

    fn whole(&self, data: &[u8]) -> Vec<u8> {
        let mut state = START;
        let rest = self.update(&mut state, data);
        self.finish(&mut state, rest, data.len() as u64)
    }
}

/// The data that a program means.
fn data(c: &mut Console, address: u32, size: u32) -> Option<Vec<u8>> {
    if c.room(address, size) < size {
        return None;
    }
    c.spend(size);
    Some(c.read_bytes(address, size as usize))
}

fn digest(c: &mut Console, kind: &Digest) -> u32 {
    let (from, size, to) = (c.a(0), c.a(1), c.a(2));
    let Some(data) = data(c, from, size) else {
        return errors::ILLEGAL_ADDRESS;
    };
    c.write_bytes(to, &kind.whole(&data));
    0
}

fn begin(c: &mut Console, kind: &Digest) -> u32 {
    let at = c.a(0);
    c.fill(at, kind.buffer + BLOCK as u32, 0);
    write_state(c, kind, at, &START);
    0
}

fn write_state(c: &mut Console, kind: &Digest, at: u32, state: &[u32]) {
    for (i, &word) in state[..kind.words].iter().enumerate() {
        c.write_word(at.wrapping_add(4 * i as u32), word);
    }
}

/// What a context has: the state, the bytes that wait, and the length of all.
fn context(c: &mut Console, kind: &Digest, at: u32) -> ([u32; 5], Vec<u8>, u64) {
    let mut state = [0; 5];
    for (i, word) in state[..kind.words].iter_mut().enumerate() {
        *word = c.read_word(at.wrapping_add(4 * i as u32));
    }
    let waiting = c.read_word(at.wrapping_add(kind.waiting)) as usize % BLOCK;
    let bytes = c.read_bytes(at.wrapping_add(kind.buffer), waiting);
    let length = c.read_long(at.wrapping_add(kind.length));
    (state, bytes, length)
}

fn go_on(c: &mut Console, kind: &Digest) -> u32 {
    let (at, from, size) = (c.a(0), c.a(1), c.a(2));
    let Some(more) = data(c, from, size) else {
        return errors::ILLEGAL_ADDRESS;
    };
    let (mut state, mut bytes, length) = context(c, kind, at);
    bytes.extend(more);
    let rest = kind.update(&mut state, &bytes);
    write_state(c, kind, at, &state);
    c.write_bytes(at.wrapping_add(kind.buffer), rest);
    c.write_word(at.wrapping_add(kind.waiting), rest.len() as u32);
    let length = length.wrapping_add(size.into());
    c.write_long(at.wrapping_add(kind.length), length);
    0
}

fn end(c: &mut Console, kind: &Digest) -> u32 {
    let (at, to) = (c.a(0), c.a(1));
    let (mut state, rest, length) = context(c, kind, at);
    let result = kind.finish(&mut state, &rest, length);
    c.write_bytes(to, &result);
    0
}

pub fn md5(c: &mut Console) -> u32 {
    digest(c, &MD5)
}

pub fn begin_md5(c: &mut Console) -> u32 {
    begin(c, &MD5)
}

pub fn go_on_md5(c: &mut Console) -> u32 {
    go_on(c, &MD5)
}

pub fn end_md5(c: &mut Console) -> u32 {
    end(c, &MD5)
}

pub fn sha1(c: &mut Console) -> u32 {
    digest(c, &SHA1)
}

pub fn begin_sha1(c: &mut Console) -> u32 {
    begin(c, &SHA1)
}

pub fn go_on_sha1(c: &mut Console) -> u32 {
    go_on(c, &SHA1)
}

pub fn end_sha1(c: &mut Console) -> u32 {
    end(c, &SHA1)
}
