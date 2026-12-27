//! What a folder on a memory card has for each file and folder: 512 bytes.

pub const ENTRY: usize = 512;
/// The longest name; what is longer loses its end.
pub const NAME: usize = 32;

/// What an entry's first half word says.
pub mod mode {
    pub const READABLE: u16 = 0x0001;
    pub const WRITEABLE: u16 = 0x0002;
    pub const FOLDER: u16 = 0x0020;
    /// It was closed after it was written; the newer modules set it.
    pub const CLOSED: u16 = 0x0080;
    pub const HIDDEN: u16 = 0x2000;
    pub const EXISTS: u16 = 0x8000;
    pub const NEW_FILE: u16 = 0x8417;
    pub const NEW_FOLDER: u16 = 0x8427;
    /// All that programs may change later.
    pub const CHANGEABLE: u16 = 0x7FCF;
}

/// Second, minute, hour, day, month and year, after a byte that is 0.
pub type Time = [u8; 8];

#[derive(Clone)]
pub struct Entry(pub [u8; ENTRY]);

impl Entry {
    pub fn new(mode: u16, name: &[u8], now: Time) -> Self {
        let mut entry = Self([0; ENTRY]);
        entry.set_mode(mode);
        entry.set_name(name);
        entry.set_created(now);
        entry.set_modified(now);
        entry
    }

    pub fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes(std::array::from_fn(|i| self.0[at + i]))
    }

    pub fn set_word(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn mode(&self) -> u16 {
        u16::from_le_bytes([self.0[0], self.0[1]])
    }

    pub fn set_mode(&mut self, mode: u16) {
        self.0[..2].copy_from_slice(&mode.to_le_bytes());
    }

    pub fn exists(&self) -> bool {
        self.mode() & mode::EXISTS != 0
    }

    pub fn is_folder(&self) -> bool {
        self.mode() & mode::FOLDER != 0
    }

    /// Bytes of a file, entries of a folder.
    pub fn length(&self) -> u32 {
        self.word(4)
    }

    pub fn set_length(&mut self, length: u32) {
        self.set_word(4, length);
    }

    pub fn cluster(&self) -> u32 {
        self.word(16)
    }

    pub fn set_cluster(&mut self, cluster: u32) {
        self.set_word(16, cluster);
    }

    pub fn set_created(&mut self, time: Time) {
        self.0[8..16].copy_from_slice(&time);
    }

    pub fn set_modified(&mut self, time: Time) {
        self.0[24..32].copy_from_slice(&time);
    }

    /// A word that programs keep here for themselves.
    pub fn set_own_word(&mut self, value: u32) {
        self.set_word(32, value);
    }

    pub fn name(&self) -> &[u8] {
        let name = &self.0[64..64 + NAME];
        let end = name.iter().position(|byte| *byte == 0);
        &name[..end.unwrap_or(NAME)]
    }

    pub fn set_name(&mut self, name: &[u8]) {
        self.0[64..64 + NAME].fill(0);
        for (to, from) in self.0[64..64 + NAME].iter_mut().zip(name) {
            *to = *from;
        }
    }

    /// As a list of a folder has it, under a name of the caller.
    pub fn listed(&self, name: &[u8]) -> [u8; 64] {
        let mut out = [0; 64];
        out[..8].copy_from_slice(&self.0[8..16]);
        out[8..16].copy_from_slice(&self.0[24..32]);
        if !self.is_folder() {
            out[16..20].copy_from_slice(&self.0[4..8]);
        }
        out[20..22].copy_from_slice(&self.0[..2]);
        out[24..28].copy_from_slice(&self.0[32..36]);
        for (to, from) in out[32..].iter_mut().zip(name) {
            *to = *from;
        }
        out
    }
}
