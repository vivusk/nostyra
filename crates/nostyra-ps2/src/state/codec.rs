//! One description of the machine that both writes and reads it: every part names its
//! fields once, see `kept`, and the codec's direction decides which way they go.

use std::collections::{BTreeMap, VecDeque};

enum Way<'a> {
    Save(&'a mut [u8]),
    Load(&'a [u8]),
    /// Only counts bytes.
    Measure,
    /// Fingerprint of the fields' names and sizes.
    #[cfg(test)]
    Describe(u64),
}

/// Items that a list grows by at a time.
const PART: usize = 1 << 12;

/// Moves values between the machine and a row of bytes, all of them little endian.
pub struct Codec<'a> {
    way: Way<'a>,
    at: usize,
    /// The bytes do not fit, or hold something that no machine has.
    wrong: bool,
}

impl<'a> Codec<'a> {
    pub fn save(to: &'a mut [u8]) -> Self {
        Self::new(Way::Save(to))
    }

    pub fn load(from: &'a [u8]) -> Self {
        Self::new(Way::Load(from))
    }

    pub fn measure() -> Self {
        Self::new(Way::Measure)
    }

    fn new(way: Way<'a>) -> Self {
        Self {
            way,
            at: 0,
            wrong: false,
        }
    }

    pub fn loads(&self) -> bool {
        matches!(self.way, Way::Load(_))
    }

    /// Bytes so far.
    pub fn position(&self) -> usize {
        self.at
    }

    pub fn refuse(&mut self) {
        self.wrong = true;
    }

    /// Whether everything was there and nothing is left over.
    pub fn is_whole(&self) -> bool {
        let size = match &self.way {
            Way::Save(to) => to.len(),
            Way::Load(from) => from.len(),
            _ => self.at,
        };
        !self.wrong && self.at == size
    }

    pub fn bytes(&mut self, value: &mut [u8]) {
        let range = self.at..self.at + value.len();
        let fits = match &mut self.way {
            Way::Save(to) => to
                .get_mut(range.clone())
                .map(|to| to.copy_from_slice(value)),
            Way::Load(from) => from
                .get(range.clone())
                .map(|from| value.copy_from_slice(from)),
            Way::Measure => Some(()),
            #[cfg(test)]
            Way::Describe(sum) => {
                mix(sum, &(value.len() as u64).to_le_bytes());
                Some(())
            }
        };
        self.wrong |= fits.is_none();
        self.at = range.end;
    }

    pub fn field(&mut self, name: &str, value: &mut impl Kept) {
        #[cfg(test)]
        if let Way::Describe(sum) = &mut self.way {
            mix(sum, name.as_bytes());
        }
        let _ = name;
        value.sync(self);
    }

    /// The length of a list. A state cannot ask for more than it has bytes.
    fn length(&mut self, now: usize) -> usize {
        let mut length = now as u32;
        length.sync(self);
        if let Way::Load(from) = &self.way {
            if length as usize > from.len().saturating_sub(self.at) {
                self.refuse();
                return 0;
            }
        }
        length as usize
    }
}

#[cfg(test)]
impl Codec<'_> {
    pub fn describe() -> Self {
        Self::new(Way::Describe(0xCBF2_9CE4_8422_2325))
    }

    /// What a list holds counts even while there is nothing in it.
    fn describe_item<T: Kept + Default>(&mut self) {
        if let Way::Describe(_) = self.way {
            T::default().sync(self);
        }
    }

    pub fn fingerprint(&self) -> u64 {
        match self.way {
            Way::Describe(sum) => sum,
            _ => 0,
        }
    }
}

/// FNV-1a.
#[cfg(test)]
fn mix(sum: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *sum = (*sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01B3);
    }
}

/// A part of the machine that belongs to its state.
pub trait Kept: Sized {
    fn sync(&mut self, codec: &mut Codec<'_>);

    /// Many of them, one behind the other.
    fn sync_all(list: &mut [Self], codec: &mut Codec<'_>) {
        for item in list {
            item.sync(codec);
        }
    }
}

macro_rules! numbers {
    ($($kind:ty),*) => {$(
        impl Kept for $kind {
            #[inline]
            fn sync(&mut self, codec: &mut Codec<'_>) {
                let mut bytes = self.to_le_bytes();
                codec.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }

            fn sync_all(list: &mut [Self], codec: &mut Codec<'_>) {
                const SIZE: usize = size_of::<$kind>();
                let mut part = [0; 4096];
                for list in list.chunks_mut(part.len() / SIZE) {
                    let bytes = &mut part[..list.len() * SIZE];
                    for (bytes, value) in bytes.as_chunks_mut().0.iter_mut().zip(&*list) {
                        *bytes = value.to_le_bytes();
                    }
                    codec.bytes(bytes);
                    for (bytes, value) in bytes.as_chunks().0.iter().zip(list) {
                        *value = Self::from_le_bytes(*bytes);
                    }
                }
            }
        }
    )*};
}
numbers!(u16, u32, u64, i16, i32, i64, f32);

impl Kept for u8 {
    #[inline]
    fn sync(&mut self, codec: &mut Codec<'_>) {
        codec.bytes(std::slice::from_mut(self));
    }

    fn sync_all(list: &mut [Self], codec: &mut Codec<'_>) {
        codec.bytes(list);
    }
}

impl Kept for bool {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        let mut byte = u8::from(*self);
        byte.sync(codec);
        *self = byte != 0;
        if byte > 1 {
            codec.refuse();
        }
    }
}

/// Places in lists; 32 bits are more than any has.
impl Kept for usize {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        let mut number = *self as u32;
        number.sync(codec);
        *self = number as usize;
    }
}

impl<T: Kept, const N: usize> Kept for [T; N] {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        T::sync_all(self, codec);
    }
}

impl<T: Kept> Kept for Box<T> {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        (**self).sync(codec);
    }
}

impl<T: Kept + Default> Kept for Option<T> {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        #[cfg(test)]
        codec.describe_item::<T>();
        let mut there = self.is_some();
        there.sync(codec);
        if codec.loads() {
            *self = there.then(T::default);
        }
        if let Some(value) = self {
            value.sync(codec);
        }
    }
}

impl<T: Kept + Default> Kept for Vec<T> {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        #[cfg(test)]
        codec.describe_item::<T>();
        let length = codec.length(self.len());
        if !codec.loads() {
            return T::sync_all(self, codec);
        }
        self.clear();
        // Little by little: a broken state may promise more than comes.
        while self.len() < length && !codec.wrong {
            let from = self.len();
            self.resize_with(length.min(from + PART), T::default);
            T::sync_all(&mut self[from..], codec);
        }
    }
}

impl<T: Kept + Default> Kept for VecDeque<T> {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        let mut list = Vec::from(std::mem::take(self));
        list.sync(codec);
        *self = list.into();
    }
}

impl<K: Kept + Default + Ord + Clone, V: Kept + Default> Kept for BTreeMap<K, V> {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        let mut list: Vec<(K, V)> = std::mem::take(self).into_iter().collect();
        list.sync(codec);
        *self = list.into_iter().collect();
    }
}

impl Kept for String {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        let mut bytes = std::mem::take(self).into_bytes();
        bytes.sync(codec);
        match String::from_utf8(bytes) {
            Ok(text) => *self = text,
            Err(_) => codec.refuse(),
        }
    }
}

impl<A: Kept, B: Kept> Kept for (A, B) {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        self.0.sync(codec);
        self.1.sync(codec);
    }
}

impl<A: Kept, B: Kept, C: Kept> Kept for (A, B, C) {
    fn sync(&mut self, codec: &mut Codec<'_>) {
        self.0.sync(codec);
        self.1.sync(codec);
        self.2.sync(codec);
    }
}

/// Says which fields of a structure belong to the state, `but` which ones do not. One that
/// is missing in both lists does not compile.
macro_rules! kept {
    ($kind:ty { $($field:ident),* $(,)? } $(but $($other:ident),* $(,)?)?) => {
        impl $crate::state::codec::Kept for $kind {
            fn sync(&mut self, codec: &mut $crate::state::codec::Codec<'_>) {
                let Self { $($field,)* $($($other: _,)*)? } = self;
                $(codec.field(stringify!($field), $field);)*
            }
        }
    };
}

/// The same for a choice: each has a number that stays.
macro_rules! kept_choice {
    ($kind:ident { $($number:literal $name:ident $(($($value:ident),*))?),* $(,)? }) => {
        impl $crate::state::codec::Kept for $kind {
            fn sync(&mut self, codec: &mut $crate::state::codec::Codec<'_>) {
                #[allow(unused_variables)]
                let mut number: u8 = match self {
                    $(Self::$name $(($($value),*))? => $number,)*
                };
                codec.field("number", &mut number);
                if codec.loads() {
                    *self = match number {
                        $($number => Self::$name $(($({
                            let $value = Default::default();
                            $value
                        }),*))?,)*
                        _ => return codec.refuse(),
                    };
                }
                match self {
                    $(Self::$name $(($($value),*))? => {
                        $($(codec.field(stringify!($value), $value);)*)?
                    })*
                }
            }
        }
    };
}
