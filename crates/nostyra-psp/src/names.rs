//! Names of files. Programs give bytes, in the letters of their country, and computers do not
//! agree on more than ASCII. So everything else is written as a percent sign and two digits
//! from here to the file on the computer, and only programs see the bytes themselves.

use std::fmt::Write;

/// At the end of the names of files that are not complete yet.
pub const UNFINISHED: &str = ".nostyra.tmp";
/// What a browser writes beside a file until it is complete.
const BROWSERS: &str = ".crswap";
/// Of a path. It has to fit into a [`Handle`](crate::system::Handle).
const MOST_NAME: usize = 127;
/// Directories in each other, and a file in the last one.
pub const MOST_PARTS: usize = 9;

/// A name as programs give it, up to the first zero, for all other places.
pub fn escape(bytes: &[u8]) -> String {
    let mut name = String::with_capacity(bytes.len());
    for &byte in bytes.iter().take_while(|&&byte| byte != 0) {
        if matches!(byte, b' '..=b'~') && byte != b'%' {
            name.push(byte.into());
        } else {
            // A text takes everything.
            let _ = write!(name, "%{byte:02X}");
        }
    }
    name
}

/// The bytes for programs. A percent sign without two digits stands for itself.
pub fn unescape(name: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let digit = |at: usize| (*after.get(at)? as char).to_digit(16);
        match (byte, digit(0), digit(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high << 4 | low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(byte);
                rest = after;
            }
        }
    }
    bytes
}

/// Files that the launcher and the web page keep beside the directory `PSP`: states, their
/// pictures, copies. They are not on the console's memory stick.
fn is_launchers(name: &str) -> bool {
    const ENDINGS: [&str; 8] = [
        ".state", ".json", ".png", ".srm", ".tmp", ".eeprom", ".mcd", ".rtc",
    ];
    let name = name.to_ascii_lowercase();
    ENDINGS.iter().any(|ending| name.ends_with(ending))
        || name.starts_with("rtc.")
        || name.contains(".before-import-")
        || name.contains(".conflict-")
}

/// Whether a part of a path is a name on all kinds of computers, and no way out of the folder.
pub fn is_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("");
    let stem = stem.trim_end().to_ascii_uppercase();
    let is_device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.ends_with(|c: char| c.is_ascii_digit()));
    let is_bad = |c: char| !matches!(c, ' '..='~') || "/\\:*?\"<>|".contains(c);
    let lower = part.to_ascii_lowercase();
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.contains(is_bad)
        && !is_device
        && ![UNFINISHED, BROWSERS]
            .iter()
            .any(|ending| lower.ends_with(ending))
}

pub fn is_path(name: &str) -> bool {
    name.len() <= MOST_NAME
        && name.split('/').count() <= MOST_PARTS
        && name.split('/').all(is_name)
        && !name.split('/').next().is_some_and(is_launchers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bytes_come_back() {
        let all: Vec<u8> = (1..=255).collect();
        assert_eq!(unescape(&escape(&all)), all);
        assert_eq!(escape(b"\x83\x5A 5%.DAT\0rest"), "%83Z 5%25.DAT");
        assert_eq!(unescape("5%.DAT %4 %"), b"5%.DAT %4 %");
    }

    #[test]
    fn only_names_for_all_computers_are_names() {
        for name in [
            "CON .txt",
            "conout$",
            "COM1",
            "a.",
            "a ",
            "",
            "..",
            "a:b",
            "é",
            "X.nostyra.tmp",
            "DATA.BIN.crswap",
        ] {
            assert!(!is_name(name), "{name:?}");
        }
        for name in [
            "slot1.state",
            "slot1.state/X",
            "auto.PNG",
            "save.srm",
            "rtc.bin",
            "1/2/3/4/5/6/7/8/9/A",
        ] {
            assert!(!is_path(name), "{name:?}");
        }
        for name in [
            "PSP/SAVEDATA/X/ICON0.PNG",
            "CONSOLE.BIN",
            "%C3%A9.DAT",
            "OPTIONS.BIN",
        ] {
            assert!(is_path(name), "{name:?}");
        }
    }
}
