//! The console's settings, made anew: `SYSCONF` and `setting.txt`. After WiiBrew,
//! "/shared2/sys/SYSCONF" and "/title/00000001/00000002/data/setting.txt".

use super::nand::{Nand, Rights};
use super::partition::Region;
use super::radio::known_remotes;

const SYSCONF: &str = "/shared2/sys/SYSCONF";
const FILE_BYTES: usize = 0x4000;

enum Value<'a> {
    Big(&'a [u8]),
    Small(&'a [u8]),
    Byte(u8),
    Long(u32),
    Flag(bool),
}

fn sysconf(region: Region) -> Vec<u8> {
    let language = u8::from(region != Region::Japan);
    let remotes = known_remotes();
    let items = [
        ("BT.DINF", Value::Big(&remotes)),
        ("BT.CDIF", Value::Big(&[0; 0x205])),
        ("BT.SENS", Value::Long(3)),
        ("BT.BAR", Value::Byte(1)),
        ("BT.SPKV", Value::Byte(0x58)),
        ("BT.MOT", Value::Byte(1)),
        ("IPL.AR", Value::Byte(0)),
        ("IPL.CB", Value::Long(0)),
        ("IPL.CD", Value::Flag(true)),
        ("IPL.CD2", Value::Flag(true)),
        ("IPL.DH", Value::Byte(0)),
        ("IPL.E60", Value::Byte(1)),
        ("IPL.EULA", Value::Flag(true)),
        ("IPL.IDL", Value::Small(&[0, 1])),
        ("IPL.LNG", Value::Byte(language)),
        ("IPL.NIK", Value::Small(&[0; 0x16])),
        // The best picture that there is, as over the right cable.
        ("IPL.PGS", Value::Byte(1)),
        ("IPL.SND", Value::Byte(1)),
        ("IPL.SSV", Value::Byte(0)),
        ("IPL.UPT", Value::Byte(0)),
        ("MPLS.MOVIE", Value::Flag(false)),
    ];
    let mut data = b"SCv0".to_vec();
    data.extend((items.len() as u16).to_be_bytes());
    let mut at = 6 + 2 * (items.len() + 1);
    let mut contents = Vec::new();
    for (name, value) in &items {
        data.extend((at as u16).to_be_bytes());
        let start = contents.len();
        let mut head = |kind: u8| {
            contents.push(kind << 5 | (name.len() as u8 - 1));
            contents.extend(name.bytes());
        };
        match value {
            Value::Big(bytes) => {
                head(1);
                contents.extend((bytes.len() as u16 - 1).to_be_bytes());
                contents.extend(*bytes);
            }
            Value::Small(bytes) => {
                head(2);
                contents.push(bytes.len() as u8 - 1);
                contents.extend(*bytes);
            }
            Value::Byte(byte) => {
                head(3);
                contents.push(*byte);
            }
            Value::Long(word) => {
                head(5);
                contents.extend(word.to_be_bytes());
            }
            Value::Flag(yes) => {
                head(7);
                contents.push(u8::from(*yes));
            }
        }
        at += contents.len() - start;
    }
    data.extend((at as u16).to_be_bytes());
    data.extend(contents);
    data.resize(FILE_BYTES - 4, 0);
    data.extend(b"SCed");
    data
}

/// Whether the television is a wide one, as programs find it in their settings.
pub fn is_wide(nand: &Nand) -> bool {
    let data = nand.file(SYSCONF).unwrap_or_default();
    width_at(data).and_then(|at| data.get(at)) == Some(&1)
}

pub fn set_wide(nand: &mut Nand, wide: bool) {
    let place = nand.file(SYSCONF).and_then(width_at);
    if let Some(at) = place {
        let done = nand.write(SYSCONF, at, &[wide.into()]);
        debug_assert!(done.is_ok());
    }
}

fn width_at(sysconf: &[u8]) -> Option<usize> {
    let name = b"IPL.AR";
    let found = sysconf.windows(name.len()).position(|part| part == name);
    found.map(|at| at + name.len())
}

/// The other file is hidden behind a changing pattern.
fn setting_txt(region: Region) -> Vec<u8> {
    let (area, video, game) = match region {
        Region::Japan => ("JPN", "NTSC", "JP"),
        Region::America => ("USA", "NTSC", "US"),
        Region::Europe => ("EUR", "PAL", "EU"),
        Region::Korea => ("KOR", "NTSC", "KR"),
    };
    let text = format!(
        "AREA={area}\r\nMODEL=RVL-001({area})\r\nDVD=0\r\nMPCH=0x7FFE\r\nCODE=LU\r\n\
         SERNO=100000001\r\nVIDEO={video}\r\nGAME={game}\r\n"
    );
    let mut bytes = text.into_bytes();
    bytes.resize(256, 0);
    let mut key = 0x73B5_DBFAu32;
    for byte in &mut bytes {
        *byte ^= key as u8;
        key = key.rotate_left(1);
    }
    bytes
}

/// Puts the files there that every console has. The memory is still empty.
pub fn fill(nand: &mut Nand, region: Region) {
    let settings = [
        (SYSCONF, sysconf(region)),
        (
            "/title/00000001/00000002/data/setting.txt",
            setting_txt(region),
        ),
    ];
    for (path, data) in settings {
        let done = nand.put(path, Rights::ALL, &data);
        debug_assert!(done.is_ok());
    }
    for folder in ["/tmp", "/sys", "/ticket", "/import", "/meta", "/shared1"] {
        nand.make_all(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_list_leads_to_its_items() {
        let data = sysconf(Region::Europe);
        assert_eq!(
            (data.len(), &data[FILE_BYTES - 4..]),
            (0x4000, &b"SCed"[..])
        );
        let half = |at: usize| usize::from(u16::from_be_bytes([data[at], data[at + 1]]));
        let count = half(4);
        let found = (0..count).find_map(|i| {
            let item = &data[half(6 + 2 * i)..half(8 + 2 * i)];
            let name = 1 + usize::from(item[0] & 31) + 1;
            (&item[1..name] == b"IPL.LNG").then(|| (item[0] >> 5, item[name..].to_vec()))
        });
        assert_eq!(found, Some((3, vec![1])));
    }

    #[test]
    fn the_television_is_as_wide_as_it_was_chosen() {
        let mut nand = Nand::default();
        set_wide(&mut nand, true);
        assert!(!is_wide(&nand));
        fill(&mut nand, Region::Japan);
        let old = nand.file(SYSCONF).map(<[u8]>::len);
        for wide in [false, true, false] {
            set_wide(&mut nand, wide);
            assert_eq!(is_wide(&nand), wide);
            assert_eq!(nand.file(SYSCONF).map(<[u8]>::len), old);
        }
    }

    #[test]
    fn the_hidden_file_comes_back() {
        let mut data = setting_txt(Region::Korea);
        let mut key = 0x73B5_DBFAu32;
        for byte in &mut data {
            *byte ^= key as u8;
            key = key.rotate_left(1);
        }
        assert!(data.starts_with(b"AREA=KOR\r\nMODEL=RVL-001(KOR)\r\n"));
    }
}
