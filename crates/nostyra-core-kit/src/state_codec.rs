//! One description of the machine's state that both writes and reads it.
//!
//! Each part lists its fields once in a `sync` method; the codec's direction decides
//! whether the fields are copied out or overwritten, so the two can never disagree.
//!
//! States of every released version stay readable. A field that comes later is listed as
//! `since <version>`; reading an older state gives it its default value.

enum Direction<'a> {
    Save(&'a mut [u8]),
    Load(&'a [u8]),
    /// Only counts bytes.
    Measure,
    /// Fingerprint of the field names and sizes.
    #[cfg(any(test, feature = "describe"))]
    Describe(u64),
}

/// Moves values between the machine and a byte buffer.
///
/// Everything small is `#[inline]`: the cores are other crates, and rewind and online play
/// save a state every frame.
pub struct StateCodec<'a> {
    direction: Direction<'a>,
    at: usize,
    version: u32,
}

impl<'a> StateCodec<'a> {
    #[inline]
    pub fn save(buffer: &'a mut [u8], at: usize, version: u32) -> Self {
        Self::new(Direction::Save(buffer), at, version)
    }

    #[inline]
    pub fn load(buffer: &'a [u8], at: usize, version: u32) -> Self {
        Self::new(Direction::Load(buffer), at, version)
    }

    #[inline]
    pub fn measure(at: usize, version: u32) -> Self {
        Self::new(Direction::Measure, at, version)
    }

    #[inline]
    fn new(direction: Direction<'a>, at: usize, version: u32) -> Self {
        Self {
            direction,
            at,
            version,
        }
    }

    #[inline]
    pub fn is_loading(&self) -> bool {
        matches!(self.direction, Direction::Load(_))
    }

    #[inline]
    pub fn position(&self) -> usize {
        self.at
    }

    /// Transfers raw bytes. The caller checks the total size first, so a short buffer
    /// only stops the copy.
    #[inline]
    pub fn bytes(&mut self, value: &mut [u8]) {
        let range = self.at..self.at + value.len();
        self.at = range.end;
        match &mut self.direction {
            Direction::Save(buffer) => {
                if let Some(target) = buffer.get_mut(range) {
                    target.copy_from_slice(value);
                }
            }
            Direction::Load(buffer) => {
                if let Some(source) = buffer.get(range) {
                    value.copy_from_slice(source);
                }
            }
            Direction::Measure => {}
            #[cfg(any(test, feature = "describe"))]
            Direction::Describe(hash) => mix(hash, &(value.len() as u64).to_le_bytes()),
        }
    }

    /// Battery RAM, which was `saved` bytes long when the state was made.
    #[inline]
    pub fn battery_ram(&mut self, memory: &mut [u8], saved: usize) {
        let kept = saved.min(memory.len());
        self.bytes(&mut memory[..kept]);
        self.at += saved - kept;
    }

    #[inline]
    pub fn item<T: StateItem>(&mut self, value: &mut T) {
        value.sync(self);
    }

    /// An item with the name it has in the program.
    #[inline]
    pub fn field<T: StateItem>(&mut self, name: &str, value: &mut T) {
        #[cfg(any(test, feature = "describe"))]
        if let Direction::Describe(hash) = &mut self.direction {
            mix(hash, name.as_bytes());
        }
        #[cfg(not(any(test, feature = "describe")))]
        let _ = name;
        value.sync(self);
    }

    /// A field that states before version `first` do not have.
    #[inline]
    pub fn later_field<T: StateItem + Default>(&mut self, first: u32, name: &str, value: &mut T) {
        if self.version >= first {
            self.field(name, value);
        } else if self.is_loading() {
            *value = T::default();
        }
    }
}

#[cfg(any(test, feature = "describe"))]
impl StateCodec<'_> {
    /// Collects a [`fingerprint`](Self::fingerprint) of what a version saves. Cores keep the
    /// ones of released versions in a test, so that no state becomes unreadable by accident.
    pub fn describe(version: u32) -> Self {
        Self::new(Direction::Describe(0xCBF2_9CE4_8422_2325), 0, version)
    }

    pub fn fingerprint(&self) -> u64 {
        match self.direction {
            Direction::Describe(hash) => hash,
            _ => 0,
        }
    }
}

/// FNV-1a.
#[cfg(any(test, feature = "describe"))]
fn mix(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
    }
}

/// A value with a fixed-size state form.
pub trait StateItem {
    fn sync(&mut self, codec: &mut StateCodec<'_>);
}

macro_rules! integer_items {
    ($($kind:ty),*) => {$(
        impl StateItem for $kind {
            #[inline]
            fn sync(&mut self, codec: &mut StateCodec<'_>) {
                let mut bytes = self.to_le_bytes();
                codec.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }
        }
    )*};
}
integer_items!(u8, u16, u32, u64, i8, i16, i32, i64);

impl StateItem for bool {
    #[inline]
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut byte = [u8::from(*self)];
        codec.bytes(&mut byte);
        *self = byte[0] != 0;
    }
}

impl<T: StateItem, const N: usize> StateItem for [T; N] {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for item in self {
            item.sync(codec);
        }
    }
}

/// Implements `StateItem` for a struct from its field list. Fields that came after version 1
/// follow as `; since 2: some, others`.
#[macro_export]
macro_rules! state_fields {
    ($kind:ty: $($field:ident),* $(,)? $(; since $first:literal: $($later:ident),* $(,)?)*) => {
        impl $crate::state_codec::StateItem for $kind {
            fn sync(&mut self, codec: &mut $crate::state_codec::StateCodec<'_>) {
                $(codec.field(stringify!($field), &mut self.$field);)*
                $($(codec.later_field($first, stringify!($later), &mut self.$later);)*)*
            }
        }
    };
}
