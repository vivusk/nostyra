//! One description of the machine's state that both writes and reads it.
//!
//! Each part lists its fields once in a `sync` method; the codec's direction decides
//! whether the fields are copied out or overwritten, so the two can never disagree.

/// Moves values between the machine and a byte buffer.
pub enum StateCodec<'a> {
    Save {
        buffer: &'a mut [u8],
        at: usize,
    },
    Load {
        buffer: &'a [u8],
        at: usize,
    },
    /// Only counts bytes.
    Measure {
        at: usize,
    },
}

impl StateCodec<'_> {
    pub fn position(&self) -> usize {
        match self {
            Self::Save { at, .. } | Self::Load { at, .. } | Self::Measure { at } => *at,
        }
    }

    /// Transfers raw bytes. The caller checks the total size first, so a short buffer
    /// only stops the copy.
    pub fn bytes(&mut self, value: &mut [u8]) {
        let size = value.len();
        match self {
            Self::Save { buffer, at } => {
                if let Some(target) = buffer.get_mut(*at..*at + size) {
                    target.copy_from_slice(value);
                }
                *at += size;
            }
            Self::Load { buffer, at } => {
                if let Some(source) = buffer.get(*at..*at + size) {
                    value.copy_from_slice(source);
                }
                *at += size;
            }
            Self::Measure { at } => *at += size,
        }
    }

    pub fn item<T: StateItem>(&mut self, value: &mut T) {
        value.sync(self);
    }
}

/// A value with a fixed-size state form.
pub trait StateItem {
    fn sync(&mut self, codec: &mut StateCodec<'_>);
}

macro_rules! integer_items {
    ($($kind:ty),*) => {$(
        impl StateItem for $kind {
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

/// Implements `StateItem` for a struct from its field list.
macro_rules! state_fields {
    ($kind:ty: $($field:ident),* $(,)?) => {
        impl $crate::state_codec::StateItem for $kind {
            fn sync(&mut self, codec: &mut $crate::state_codec::StateCodec<'_>) {
                $($crate::state_codec::StateItem::sync(&mut self.$field, codec);)*
            }
        }
    };
}
pub(crate) use state_fields;
