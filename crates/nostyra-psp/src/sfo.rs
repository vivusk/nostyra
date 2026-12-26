//! `PARAM.SFO`: the names and numbers that belong to a saved game.

use crate::names::{escape, unescape};

/// Texts and blocks of bytes, or numbers. The number is the one in the file.
mod format {
    pub const BYTES: u16 = 0x0004;
    pub const TEXT: u16 = 0x0204;
    pub const NUMBER: u16 = 0x0404;
}

/// Bytes of the list of files, and of one entry in it: a name, a sum, and some zeros.
const LIST: usize = 3168;
const LIST_ENTRY: usize = 32;
const NAME: usize = 13;
const PARAMETERS: usize = 128;

/// What a saved game tells about itself.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Sfo {
    /// Of the game.
    pub title: String,
    pub name: String,
    pub detail: String,
    pub level: u32,
    /// Names are as `names.rs` has them.
    pub directory: String,
    /// Files that the program gave a key for.
    pub secure: Vec<String>,
    /// Those are encrypted. Another emulator or a console has written them.
    pub is_encrypted: bool,
}

fn word(bytes: &[u8], at: usize) -> usize {
    let bytes = bytes.get(at..).and_then(|bytes| bytes.first_chunk());
    bytes.map_or(0, |bytes| u32::from_le_bytes(*bytes) as usize)
}

/// A text ends with a zero, or with the bytes.
pub fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&byte| byte == 0);
    String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]).into_owned()
}

impl Sfo {
    /// `None` if this is not such a file. Entries that lead out of it are left out.
    pub fn read(data: &[u8]) -> Option<Self> {
        if !data.starts_with(b"\0PSF") {
            return None;
        }
        let (keys, values) = (word(data, 8), word(data, 12));
        let mut sfo = Self::default();
        let mut is_known = false;
        for i in 0..word(data, 16).min(64) {
            let entry = 20 + 16 * i;
            let key = data.get(keys.saturating_add(word(data, entry) & 0xFFFF)..);
            let from = values.saturating_add(word(data, entry + 12));
            let to = from.saturating_add(word(data, entry + 4));
            let (Some(key), Some(value)) = (key, data.get(from..to)) else {
                continue;
            };
            match text(&key[..key.len().min(32)]).as_str() {
                "TITLE" => sfo.title = text(value),
                "SAVEDATA_TITLE" => sfo.name = text(value),
                "SAVEDATA_DETAIL" => sfo.detail = text(value),
                "SAVEDATA_DIRECTORY" => sfo.directory = escape(value),
                "PARENTAL_LEVEL" => sfo.level = word(value, 0) as u32,
                "SAVEDATA_PARAMS" => {
                    is_known = !value.is_empty();
                    sfo.is_encrypted = value.first().is_some_and(|&how| how != 0);
                }
                "SAVEDATA_FILE_LIST" => {
                    let (entries, _) = value.as_chunks::<LIST_ENTRY>();
                    let names = entries.iter().map(|entry| escape(&entry[..NAME]));
                    sfo.secure = names.filter(|name| !name.is_empty()).collect();
                }
                _ => {}
            }
        }
        // Without that, nobody knows whether its files are encrypted, and they may only be read.
        is_known.then_some(sfo)
    }

    pub fn write(&self) -> Vec<u8> {
        let bytes = |text: &str, room: usize| {
            let mut end = text.len().min(room - 1);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let mut bytes = text.as_bytes()[..end].to_vec();
            bytes.push(0);
            bytes
        };
        let mut list = Vec::with_capacity(LIST);
        for name in self.secure.iter().take(LIST / LIST_ENTRY) {
            let mut entry = unescape(name);
            entry.truncate(NAME);
            entry.resize(LIST_ENTRY, 0);
            list.extend(entry);
        }
        list.resize(LIST, 0);
        let mut directory = unescape(&self.directory);
        directory.truncate(63);
        directory.push(0);
        let level = self.level.to_le_bytes().to_vec();
        // By name, as they have to be, with the room that each of them has.
        let entries = [
            ("CATEGORY", format::TEXT, b"MS\0".to_vec(), 4),
            ("PARENTAL_LEVEL", format::NUMBER, level, 4),
            (
                "SAVEDATA_DETAIL",
                format::TEXT,
                bytes(&self.detail, 1024),
                1024,
            ),
            ("SAVEDATA_DIRECTORY", format::TEXT, directory, 64),
            ("SAVEDATA_FILE_LIST", format::BYTES, list, LIST),
            // All zeros: nothing is encrypted.
            (
                "SAVEDATA_PARAMS",
                format::BYTES,
                vec![0; PARAMETERS],
                PARAMETERS,
            ),
            ("SAVEDATA_TITLE", format::TEXT, bytes(&self.name, 128), 128),
            ("TITLE", format::TEXT, bytes(&self.title, 128), 128),
        ];
        let (mut table, mut keys, mut values) = (Vec::new(), Vec::new(), Vec::new());
        for (key, format, value, room) in &entries {
            table.extend((keys.len() as u16).to_le_bytes());
            table.extend(format.to_le_bytes());
            for number in [value.len(), *room, values.len()] {
                table.extend((number as u32).to_le_bytes());
            }
            keys.extend(key.as_bytes());
            keys.push(0);
            values.extend(value);
            values.resize(values.len() + room - value.len(), 0);
        }
        keys.resize(keys.len().next_multiple_of(4), 0);
        let keys_at = 20 + table.len();
        let mut file = b"\0PSF\x01\x01\0\0".to_vec();
        for number in [keys_at, keys_at + keys.len(), entries.len()] {
            file.extend((number as u32).to_le_bytes());
        }
        [file, table, keys, values].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let sfo = Sfo {
            title: "A game".into(),
            name: "Chapter 1".into(),
            // Cut where a letter ends.
            detail: "é".repeat(700),
            level: 3,
            directory: "TEST00001DATA0".into(),
            secure: vec!["DATA.BIN".into(), "THIRTEEN.BIN1".into()],
            is_encrypted: false,
        };
        let data = sfo.write();
        assert_eq!(data.len(), 4912);
        let expected = Sfo {
            detail: "é".repeat(511),
            ..sfo
        };
        assert_eq!(Sfo::read(&data), Some(expected));
    }

    #[test]
    fn damaged_files_do_no_harm() {
        let data = Sfo::default().write();
        for end in 0..data.len().min(600) {
            let _ = Sfo::read(&data[..end]);
        }
        for at in 0..200 {
            for value in [0, 0x7F, 0xFF] {
                let mut data = data.clone();
                data[at] = value;
                let _ = Sfo::read(&data);
            }
        }
        assert_eq!(Sfo::read(b"something else"), None);
    }
}
