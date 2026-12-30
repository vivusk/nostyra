//! The two vector units. A program runs from its start to its end at once; what it took
//! is counted afterwards, so nobody ever sees it half done.
//!
//! What a program sees of the pipelines is the same here and in translated code:
//! - a result of a calculation or a load can be used four pairs later; whoever wants it
//!   earlier waits;
//! - the flags of a calculation show after four cycles, and nobody waits for them;
//! - a quotient shows after 7 or 13 cycles, or when the program waits for it;
//! - a branch does not see the integer register that the pair before it wrote, unless it
//!   had to wait for something else. Programs of games count on both.
//!
//! The flags for overflow and underflow are always clear.

pub mod elementary;
pub mod lower;
pub mod pair;
pub mod plan;
pub mod planned;
pub mod run;
pub mod upper;

use pair::Pair;

/// Bits of the status register: zero and sign, and the same for ever since they were
/// cleared; division of nothing by nothing, division by zero.
pub mod status {
    pub const ZERO: u32 = 1;
    pub const SIGN: u32 = 1 << 1;
    pub const INVALID: u32 = 1 << 4;
    pub const DIVIDED: u32 = 1 << 5;
    pub const STICKY: u32 = 0xFC0;
}

pub type Vector = [u32; 4];

/// The registers, as translated code finds them.
#[derive(Clone, PartialEq, Debug)]
#[repr(C, align(16))]
pub struct Registers {
    pub vf: [Vector; 32],
    pub acc: Vector,
    /// 16 bits each; the rest is zero.
    pub vi: [u32; 16],
    pub q: u32,
    pub p: u32,
    pub i: u32,
    pub r: u32,
    pub mac: u32,
    pub status: u32,
    pub clip: u32,
    /// Where the next program goes on that does not say where, in pairs.
    pub pc: u32,
}

kept!(Registers {
    vf,
    acc,
    vi,
    q,
    p,
    i,
    r,
    mac,
    status,
    clip,
    pc
});

pub struct Vu {
    pub reg: Registers,
    /// 64 bits a pair.
    pub code: Vec<u8>,
    /// Bytes of data, 16 a vector.
    pub data: Vec<u8>,
    pairs: Vec<Option<Pair>>,
    /// What `xtop` and `xitop` give.
    pub top: u32,
    pub itop: u32,
    /// Whether anything in the code memory looks at the flags of calculations, and at
    /// the bits of the status register that stay. If not, they are not kept.
    pub looks_at_mac: bool,
    pub looks_at_status: bool,
    pub(crate) looks_known: bool,
    /// Pairs run, for measuring.
    pub pairs_run: u64,
    /// The main processor was seen to look at the flags of the first unit.
    pub status_wanted: bool,
    planned: planned::Programs,
}

kept!(Vu { reg, code, data, top, itop, status_wanted }
    but pairs, looks_at_mac, looks_at_status, looks_known, pairs_run, planned);

impl std::ops::Deref for Vu {
    type Target = Registers;
    fn deref(&self) -> &Registers {
        &self.reg
    }
}

impl std::ops::DerefMut for Vu {
    fn deref_mut(&mut self) -> &mut Registers {
        &mut self.reg
    }
}

impl Vu {
    /// `bytes`: 4 KiB for the first unit, 16 KiB for the second, of code and of data.
    pub fn new(bytes: usize) -> Self {
        let mut vf = [[0; 4]; 32];
        vf[0][3] = 0x3F80_0000;
        Self {
            reg: Registers {
                vf,
                acc: [0; 4],
                vi: [0; 16],
                q: 0,
                p: 0,
                i: 0,
                r: 0x3F80_0000,
                mac: 0,
                status: 0,
                clip: 0,
                pc: 0,
            },
            code: vec![0; bytes],
            data: vec![0; bytes],
            pairs: vec![None; bytes / 8],
            top: 0,
            itop: 0,
            looks_at_mac: false,
            looks_at_status: false,
            looks_known: false,
            pairs_run: 0,
            status_wanted: false,
            planned: planned::Programs::default(),
        }
    }

    /// Whether this may have come out of a program: see `state`.
    pub fn is_possible(&self, bytes: usize) -> bool {
        (self.code.len(), self.data.len()) == (bytes, bytes)
            && self.reg.vf[0] == [0, 0, 0, 0x3F80_0000]
            && self.reg.vi[0] == 0
            && self.reg.vi.iter().all(|value| *value <= 0xFFFF)
    }

    pub fn set_vector(&mut self, number: usize, value: Vector) {
        if number != 0 {
            self.reg.vf[number] = value;
        }
    }

    #[inline(always)]
    pub fn load(&self, at: u32) -> Vector {
        let at = (at as usize * 16) & (self.data.len() - 1);
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&self.data[at..at + 16]);
        let all = u128::from_le_bytes(bytes);
        [0, 32, 64, 96].map(|shift| (all >> shift) as u32)
    }

    /// Stores the fields in `fields`, x being the highest of the four bits.
    #[inline(always)]
    pub fn store(&mut self, at: u32, fields: u32, value: Vector) {
        let mut all = value;
        if fields != 15 {
            all = self.load(at);
            upper::put(&mut all, fields, &value);
        }
        let at = (at as usize * 16) & (self.data.len() - 1);
        let words = self.data[at..at + 16].as_chunks_mut::<4>().0;
        for (to, word) in words.iter_mut().zip(all) {
            *to = word.to_le_bytes();
        }
    }

    /// Writes program code. Gives whether anything changed.
    pub fn write_code(&mut self, at: usize, bytes: &[u8]) -> bool {
        let mut changed = false;
        for (i, chunk) in bytes.chunks(8).enumerate() {
            let at = (at + i * 8) & (self.code.len() - 1);
            let Some(old) = self.code.get_mut(at..at + chunk.len()) else {
                break;
            };
            if old != chunk {
                old.copy_from_slice(chunk);
                self.pairs[at / 8] = None;
                changed = true;
            }
        }
        if changed {
            self.looks_known = false;
        }
        changed
    }

    /// Everything that is derived from the code memory is made anew.
    pub fn forget_code(&mut self) {
        self.pairs.fill(None);
        self.looks_known = false;
    }

    pub fn words(&self, pc: u32) -> (u32, u32) {
        let at = (pc as usize * 8) & (self.code.len() - 1);
        let word = |at: usize| {
            u32::from_le_bytes([
                self.code[at],
                self.code[at + 1],
                self.code[at + 2],
                self.code[at + 3],
            ])
        };
        (word(at + 4), word(at))
    }

    pub fn pair(&mut self, pc: u32) -> Pair {
        let at = pc as usize & (self.pairs.len() - 1);
        if let Some(pair) = self.pairs[at] {
            return pair;
        }
        let (upper, lower) = self.words(pc);
        let pair = Pair::new(upper, lower);
        self.pairs[at] = Some(pair);
        pair
    }

    /// Finds out which flags the code memory's instructions look at.
    pub fn look_at_code(&mut self) {
        if self.looks_known {
            return;
        }
        self.looks_known = true;
        self.planned.content_changed();
        // The main processor may look at them as well.
        (self.looks_at_mac, self.looks_at_status) = (self.status_wanted, self.status_wanted);
        for pc in 0..self.pairs.len() as u32 {
            let (upper, lower) = self.words(pc);
            if upper >> 31 != 0 {
                continue;
            }
            match lower >> 25 {
                0x14 | 0x16 | 0x17 => self.looks_at_status = true,
                0x18 | 0x1A | 0x1B => self.looks_at_mac = true,
                _ => {}
            }
        }
    }
}
