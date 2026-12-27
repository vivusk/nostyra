//! The two consoles that share this core, and in what they differ all the time: clocks and
//! main memory.

/// The memory that both have, at address 0.
pub const RAM_BYTES: usize = 24 * 1024 * 1024;
/// The Wii has more, and its programs find it at this address.
pub const MORE_AT: u32 = 0x1000_0000;
pub const MORE_BYTES: usize = 64 * 1024 * 1024;
/// A place behind all memory, with room for a length to be added.
const NOWHERE: usize = 0x7000_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Model {
    #[default]
    GameCube,
    Wii,
}

impl Model {
    /// Games of the Wii showed what was missing in parts that both consoles share: marks that
    /// call the game, a constant alpha, operations on the picture's bits, and copies that keep
    /// their alpha while drawing does not change it. The GameCube goes without until its games
    /// were played with them.
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Wii)
    }

    /// Clock of the main processor.
    pub const fn hz(self) -> u64 {
        match self {
            Self::GameCube => 486_000_000,
            Self::Wii => 729_000_000,
        }
    }

    /// The picture has 13.5 million dots a second.
    pub const fn cycles_per_dot(self) -> u64 {
        self.hz() / 13_500_000
    }

    /// The sound output divides the 54 MHz of the picture by 1124 or 1686, so its 48 and 32
    /// kHz are a little faster: recordings beside another emulator drifted by 0.09 % with the
    /// round numbers.
    pub const fn cycles_at_48(self) -> u64 {
        self.hz() / 1_000_000 * 1124 / 54
    }

    pub const fn cycles_at_32(self) -> u64 {
        self.hz() / 1_000_000 * 1686 / 54
    }

    pub const fn memory_bytes(self) -> usize {
        match self {
            Self::GameCube => RAM_BYTES,
            Self::Wii => RAM_BYTES + MORE_BYTES,
        }
    }

    /// The bits of an address that the graphics processor has.
    pub const fn graphics_bits(self) -> u32 {
        match self {
            Self::GameCube => 0x03FF_FFFF,
            Self::Wii => 0x1FFF_FFFF,
        }
    }
}

/// Where a physical address lies in `Console::ram`, which has the Wii's second memory right
/// behind the first. What is in neither lies behind the end; so does the second memory on a
/// GameCube.
pub const fn place_of(address: u32) -> usize {
    if (address as usize) < RAM_BYTES {
        address as usize
    } else if address >> 26 == MORE_AT >> 26 {
        (address - MORE_AT) as usize + RAM_BYTES
    } else {
        NOWHERE
    }
}

/// The same for an address of the graphics processor. How much memory there is says which
/// console it is.
pub fn graphics_place(ram: &[u8], address: u32) -> usize {
    let model = if ram.len() > RAM_BYTES {
        Model::Wii
    } else {
        Model::GameCube
    };
    place_of(address & model.graphics_bits())
}

/// The other way round, for places in memory.
pub const fn address_of(place: usize) -> u32 {
    if place < RAM_BYTES {
        place as u32
    } else {
        (place - RAM_BYTES) as u32 + MORE_AT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_memories_have_their_places() {
        for (address, place) in [
            (0, 0),
            (0x017F_FFFF, RAM_BYTES - 1),
            (0x0180_0000, NOWHERE),
            (0x1000_0000, RAM_BYTES),
            (0x13FF_FFFF, RAM_BYTES + MORE_BYTES - 1),
            (0x1400_0000, NOWHERE),
        ] {
            assert_eq!(place_of(address), place, "{address:X}");
            if place != NOWHERE {
                assert_eq!(address_of(place), address);
            }
        }
    }

    #[test]
    fn both_clocks_come_out_even() {
        for model in [Model::GameCube, Model::Wii] {
            assert_eq!(model.cycles_at_48() * 54, model.hz() / 1_000_000 * 1124);
            assert_eq!(model.cycles_at_32() * 54, model.hz() / 1_000_000 * 1686);
            assert_eq!(model.cycles_per_dot() * 13_500_000, model.hz());
        }
    }
}
