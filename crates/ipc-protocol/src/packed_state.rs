//! What a `.state` file holds: the core's bytes, packed with LZ4 behind [`MAGIC`] and their
//! length. States of the later consoles are 20 to 160 MB of mostly empty memory, and each one
//! is uploaded whole. Files without the magic are plain core data, as every version before
//! 0.8.0 wrote them, and are read as such. The sidecar's length and CRC are of the core's
//! bytes, so an older version calls a packed file damaged and never gives it to a core.

use std::borrow::Cow;

const MAGIC: &[u8; 8] = b"NSTATEZ\x01";
/// [`MAGIC`] and the length of the core's bytes (u64, little endian).
const HEADER_LEN: usize = 16;

/// The contents of the file for `state`: never longer than it, and the state itself when
/// packing does not help.
pub fn pack_state(state: &[u8]) -> Cow<'_, [u8]> {
    let mut file = vec![0; HEADER_LEN + lz4_flex::block::get_maximum_output_size(state.len())];
    let Ok(packed) = lz4_flex::block::compress_into(state, &mut file[HEADER_LEN..]) else {
        return Cow::Borrowed(state);
    };
    if HEADER_LEN + packed >= state.len() {
        return Cow::Borrowed(state);
    }
    file.truncate(HEADER_LEN + packed);
    file[..MAGIC.len()].copy_from_slice(MAGIC);
    file[MAGIC.len()..HEADER_LEN].copy_from_slice(&(state.len() as u64).to_le_bytes());
    Cow::Owned(file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnpackError {
    Damaged,
    /// Bytes of the state, more than the core's cap.
    TooLarge(u64),
}

/// The core's bytes in `file`, at most `max_state_bytes` of them.
pub fn unpack_state(file: Vec<u8>, max_state_bytes: u64) -> Result<Vec<u8>, UnpackError> {
    let within_cap = |len: u64| match len > max_state_bytes {
        true => Err(UnpackError::TooLarge(len)),
        false => usize::try_from(len).map_err(|_| UnpackError::TooLarge(len)),
    };
    let header = file
        .split_first_chunk::<HEADER_LEN>()
        .filter(|(header, _)| header.starts_with(MAGIC));
    let Some((header, packed)) = header else {
        within_cap(file.len() as u64)?;
        return Ok(file);
    };
    let len = header[MAGIC.len()..]
        .try_into()
        .map(u64::from_le_bytes)
        .map_err(|_| UnpackError::Damaged)?;
    let state = lz4_flex::block::decompress(packed, within_cap(len)?);
    state
        .ok()
        .filter(|state| state.len() as u64 == len)
        .ok_or(UnpackError::Damaged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Vec<u8> {
        (0..100_000u32).map(|i| (i / 900) as u8).collect()
    }

    #[test]
    fn a_state_comes_back_from_a_smaller_file() {
        let state = state();
        let file = pack_state(&state).into_owned();
        assert!(file.len() < state.len() / 10, "{}", file.len());
        assert_eq!(unpack_state(file, 100_000), Ok(state));
    }

    #[test]
    fn what_does_not_shrink_stays_as_it_is() {
        for state in [&b""[..], b"abc", b"0123456789abcdefghij"] {
            assert_eq!(&*pack_state(state), state);
            assert_eq!(unpack_state(state.to_vec(), 20).as_deref(), Ok(state));
        }
    }

    #[test]
    fn plain_files_of_older_versions_are_read() {
        assert_eq!(unpack_state(state(), 100_000), Ok(state()));
    }

    #[test]
    fn the_cap_is_that_of_the_state() {
        let file = pack_state(&state()).into_owned();
        assert!(file.len() < 99_999);
        for file in [file, state()] {
            assert_eq!(
                unpack_state(file, 99_999),
                Err(UnpackError::TooLarge(100_000))
            );
        }
    }

    #[test]
    fn a_damaged_file_is_refused_or_left_to_the_crc() {
        let state = state();
        let file = pack_state(&state).into_owned();
        assert_eq!(
            unpack_state(file[..file.len() - 9].to_vec(), 100_000),
            Err(UnpackError::Damaged)
        );
        for at in HEADER_LEN..file.len() {
            let mut bad = file.clone();
            bad[at] ^= 0x41;
            if let Ok(read) = unpack_state(bad, 100_000) {
                assert_eq!(read.len(), state.len(), "{at}");
            }
        }
        let mut longer = file.clone();
        longer[MAGIC.len()] ^= 1;
        assert_eq!(unpack_state(longer, 200_000), Err(UnpackError::Damaged));
    }
}
