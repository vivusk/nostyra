//! What is plugged into a remote: the Nunchuk. After WiiBrew, "Wiimote/Extension Controllers"
//! and "Nunchuck".

use super::remote::gravity;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nunchuk {
    pub c: bool,
    pub z: bool,
    /// Right and up, from -1 to 1.
    pub stick: [f32; 2],
    /// In g: right, forward, up.
    pub acceleration: [f32; 3],
}

impl Default for Nunchuk {
    fn default() -> Self {
        Self {
            c: false,
            z: false,
            stick: [0.0; 2],
            acceleration: [0.0, 0.0, 1.0],
        }
    }
}

/// How far the stick goes from its middle at 128.
const STICK: f32 = 100.0;
const IDENTITY: [u8; 6] = [0, 0, 0xA4, 0x20, 0, 0];

/// Where the program puts the key for what the Nunchuk sends, and switches that on.
const KEY: usize = 0x40;
const KEY_BYTES: usize = 16;
const SCRAMBLES: usize = 0xF0;
const ON: u8 = 0xAA;
/// For how many moments of the radio the tables of a key are looked for, and how many lie
/// between two looks: a look goes through all memory.
const PATIENCE: u8 = 100;
const PAUSE: u8 = 20;
/// Both tables of the key without anything in it.
const NO_KEY: u8 = 0x97;

/// The registers of whatever is plugged in.
#[derive(Clone)]
pub struct Registers {
    pub memory: [u8; 0x100],
    /// The program undoes `(byte ^ tables[8..][i]) + tables[..8][i]`, so with zeros everything
    /// is sent as it is.
    pub tables: [u8; 16],
    /// A new key arrived whose tables are not known yet: for how many moments they are still
    /// looked for.
    pub asks: u8,
}

impl Default for Registers {
    fn default() -> Self {
        let mut memory = [0; 0x100];
        memory[0xFA..].copy_from_slice(&IDENTITY);
        let calibration = calibration();
        memory[0x20..0x30].copy_from_slice(&calibration);
        memory[0x30..0x40].copy_from_slice(&calibration);
        Self {
            memory,
            tables: [0; 16],
            asks: 0,
        }
    }
}

/// The tables for a key. How they come from it is written down nowhere, but the program needs
/// them too: the library in the games keeps them right behind its key.
fn tables(key: &[u8; KEY_BYTES], ram: &[u8]) -> Option<[u8; 16]> {
    if *key == [0; KEY_BYTES] {
        return Some([NO_KEY; 16]);
    }
    let (words, _) = ram.as_chunks::<4>();
    let (first, rest) = key.split_first_chunk::<4>()?;
    let places = words.iter().enumerate().filter(|(_, word)| *word == first);
    places
        .filter_map(|(i, _)| ram.get(i * 4 + 4..)?.strip_prefix(rest)?.first_chunk())
        .find(|tables| **tables != [0; 16])
        .copied()
}

/// How strong nothing and 1 g are, then the ends and the middle of the stick, and two sums. As
/// games read it: see `docs/system-architecture.md`.
fn calibration() -> [u8; 16] {
    let ends = [128 + STICK as u8, 128 - STICK as u8, 128];
    let mut block = [0; 16];
    block[..3].fill((gravity(0.0) >> 2) as u8);
    block[4..7].fill((gravity(1.0) >> 2) as u8);
    block[8..11].copy_from_slice(&ends);
    block[11..14].copy_from_slice(&ends);
    let sum = block[..14].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    block[14] = sum.wrapping_add(0x55);
    block[15] = sum.wrapping_add(0xAA);
    block
}

impl Registers {
    /// After the program wrote here: a switch or the last part of the key.
    pub fn written(&mut self, place: usize, bytes: usize) {
        let written = place..place + bytes;
        if written.contains(&SCRAMBLES) {
            self.tables = [0; 16];
            self.asks = 0;
        }
        if written.contains(&(KEY + KEY_BYTES - 1)) && self.memory[SCRAMBLES] == ON {
            self.asks = PATIENCE;
        }
    }

    /// The key just arrived.
    pub fn is_new_key(&self) -> bool {
        self.asks == PATIENCE
    }

    /// A moment passed. `false`: there are no tables for this key, and nobody looks any more.
    pub fn look_for_tables(&mut self, ram: &[u8]) -> bool {
        if self.asks == 0 {
            return true;
        }
        // A damaged state may have more.
        let left = self.asks.min(PATIENCE);
        let is_time = (PATIENCE - left).is_multiple_of(PAUSE);
        self.asks = left - 1;
        if is_time {
            if let Some(tables) = tables(&self.key(), ram) {
                (self.tables, self.asks) = (tables, 0);
                return true;
            }
        }
        self.asks != 0
    }

    fn key(&self) -> [u8; KEY_BYTES] {
        std::array::from_fn(|i| self.memory[KEY + i])
    }

    /// What the program gets for data that is at this place.
    pub fn scramble(&self, place: usize, data: &mut [u8]) {
        for (i, byte) in data.iter_mut().enumerate() {
            let i = (place + i) % 8;
            *byte = byte.wrapping_sub(self.tables[i]) ^ self.tables[8 + i];
        }
    }

    /// Puts what the Nunchuk measures where the remote reads it.
    pub fn measure(&mut self, nunchuk: &Nunchuk) -> [u8; 6] {
        let stick = nunchuk
            .stick
            .map(|by| (128.0 + by.clamp(-1.0, 1.0) * STICK) as u8);
        let [x, y, z] = nunchuk.acceleration.map(gravity);
        let buttons = u8::from(!nunchuk.c) << 1 | u8::from(!nunchuk.z);
        let low = (z & 3) << 6 | (y & 3) << 4 | (x & 3) << 2;
        let high = [x, y, z].map(|by| (by >> 2) as u8);
        let data = [
            stick[0],
            stick[1],
            high[0],
            high[1],
            high[2],
            low as u8 | buttons,
        ];
        self.memory[8..14].copy_from_slice(&data);
        self.memory[..6].copy_from_slice(&data);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_HERE: [u8; 16] = *b"a key of 16 byte";

    /// What the library in the games does with a byte.
    fn undone(tables: &[u8; 16], place: usize, byte: u8) -> u8 {
        (byte ^ tables[8 + place % 8]).wrapping_add(tables[place % 8])
    }

    #[test]
    fn the_program_understands_what_is_sent() {
        let mut registers = Registers::default();
        let plain = registers.memory;
        registers.memory[SCRAMBLES] = ON;
        registers.memory[KEY..KEY + 16].copy_from_slice(&KEY_HERE);
        registers.written(KEY + 12, 4);
        // The key alone somewhere else, and then with its tables.
        let mut ram = vec![0; 0x100];
        ram[0x20..0x30].copy_from_slice(&KEY_HERE);
        assert_eq!(tables(&registers.key(), &ram), None);
        assert!((0..PATIENCE / 2).all(|_| registers.look_for_tables(&ram)));
        assert_eq!(registers.tables, [0; 16]);
        ram[0x84..0x94].copy_from_slice(&KEY_HERE);
        for (i, byte) in ram[0x94..0xA4].iter_mut().enumerate() {
            *byte = (i as u8 + 3).wrapping_mul(41);
        }
        // It takes until the next look.
        (0..PAUSE).for_each(|_| assert!(registers.look_for_tables(&ram)));
        assert_ne!(registers.tables, [0; 16]);
        assert_eq!(registers.asks, 0);
        let mut data = plain;
        registers.scramble(0x20, &mut data[0x20..0x40]);
        for place in 0x20..0x40 {
            let byte = undone(&registers.tables, place, data[place]);
            assert_eq!(byte, plain[place]);
        }
        // Switched off, everything is as it is.
        registers.written(SCRAMBLES, 1);
        let mut data = plain;
        registers.scramble(0, &mut data);
        assert_eq!(data, plain);
    }

    #[test]
    fn a_program_without_tables_is_not_searched_for_ever() {
        let mut registers = Registers::default();
        registers.memory[SCRAMBLES] = ON;
        registers.memory[KEY..KEY + 16].copy_from_slice(&KEY_HERE);
        registers.written(KEY, 16);
        let failed = (0..1000).filter(|_| !registers.look_for_tables(&[0; 64]));
        assert_eq!(failed.count(), 1);
        assert_eq!((registers.asks, registers.tables), (0, [0; 16]));
    }

    #[test]
    fn damaged_or_short_memory_has_no_tables() {
        assert_eq!(tables(&KEY_HERE, &[]), None);
        assert_eq!(tables(&KEY_HERE, &KEY_HERE), None);
        assert_eq!(tables(&[0; 16], &[]), Some([NO_KEY; 16]));
    }
}
