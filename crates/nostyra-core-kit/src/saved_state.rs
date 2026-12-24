//! Save-state files: a header, then the machine's fields.

use crate::state_codec::StateCodec;

/// The tag, the version, and how much battery RAM there is.
const HEADER: usize = 16;

/// A machine whose state can be saved. States are the same on every platform, and later
/// versions of a core keep reading those of earlier ones.
pub trait SavedState {
    /// Goes up by one when a release changes what is saved. Never change or reorder the
    /// fields of a released version: add new ones as `since` the next version. Check it
    /// with `StateCodec::describe`.
    const VERSION: u32;
    /// The most battery RAM any cartridge has, in bytes.
    const MAX_BATTERY_RAM: usize;

    /// Names the system the state belongs to.
    fn tag(&self) -> [u8; 8];

    fn battery_ram_size(&self) -> usize;

    /// Passes every field through the codec. `battery_ram` is the size in the state, for
    /// [`StateCodec::battery_ram`]. Bring values that serve as index, shift or divisor back
    /// into range: the file may be damaged.
    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize);

    /// Whether a state fits this machine, from its first fields. Refused states change
    /// nothing.
    fn accepts(&mut self, _fields: &[u8]) -> bool {
        true
    }

    fn size_of_version(&mut self, version: u32, battery_ram: usize) -> usize {
        let mut codec = StateCodec::measure(HEADER, version);
        self.sync_state(&mut codec, battery_ram);
        codec.position()
    }

    fn state_size(&mut self) -> usize {
        self.size_of_version(Self::VERSION, self.battery_ram_size())
    }

    /// Writes a state; false if the buffer is too small.
    fn save_state(&mut self, buffer: &mut [u8]) -> bool {
        if buffer.len() < self.state_size() {
            return false;
        }
        let battery_ram = self.battery_ram_size();
        buffer[..8].copy_from_slice(&self.tag());
        buffer[8..12].copy_from_slice(&Self::VERSION.to_le_bytes());
        buffer[12..HEADER].copy_from_slice(&(battery_ram as u32).to_le_bytes());
        self.sync_state(
            &mut StateCodec::save(buffer, HEADER, Self::VERSION),
            battery_ram,
        );
        true
    }

    /// Restores a state of this or an earlier version; false (and no change) if it is not
    /// one of ours.
    fn load_state(&mut self, buffer: &[u8]) -> bool {
        let Some((header, _)) = buffer.split_first_chunk::<HEADER>() else {
            return false;
        };
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        let (version, battery_ram) = (word(8), word(12) as usize);
        if header[..8] != self.tag()
            || !(1..=Self::VERSION).contains(&version)
            || battery_ram > Self::MAX_BATTERY_RAM
            || buffer.len() < self.size_of_version(version, battery_ram)
            || !self.accepts(&buffer[HEADER..])
        {
            return false;
        }
        self.sync_state(&mut StateCodec::load(buffer, HEADER, version), battery_ram);
        true
    }
}
