//! The partitions of a Wii disc, and which discs can be read at all. After WiiBrew, "Wii disc".
//!
//! The partitions of the discs in the shops are encrypted, and this core has no key. It
//! plays discs whose contents were decrypted before: RVZ files, and plain images that say so in
//! their header.

use crate::disc::Disc;
use crate::wii::ios::word;
use nostyra_core_kit::state_fields;

/// The word that marks each kind of disc.
const WII: u32 = 0x5D1C_9EA3;
const GAMECUBE: u32 = 0xC233_9F3D;
const TABLES: u64 = 0x4_0000;
const REGION: u64 = 0x4_E000;
/// The ticket is in front of a partition's description.
const TICKET_BYTES: usize = 0x2A4;
const MOST_PARTITIONS: u32 = 64;
const MOST_TMD_BYTES: u32 = 0x49E4;

pub const ENCRYPTED: &str = "This Wii disc is still encrypted, and Nostyra has no key for it. \
     It plays .rvz files and disc images that are already decrypted.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    GameCube,
    Wii,
}

impl Kind {
    /// By the first bytes of a disc.
    pub fn of(head: &[u8]) -> Option<Self> {
        if word(head, 0x18) == WII {
            Some(Self::Wii)
        } else if word(head, 0x1C) == GAMECUBE {
            Some(Self::GameCube)
        } else {
            None
        }
    }
}

/// Where a partition's contents are.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// As they are, from here on.
    Plain(u64),
    /// The file knows how.
    Packed(usize),
}

#[derive(Clone, Debug)]
pub struct Partition {
    /// Where it begins on the disc.
    pub at: u64,
    /// 0: the game. 1: updates for the console. Others: channels.
    pub kind: u32,
    pub ticket: Vec<u8>,
    /// What the title is and needs ("title metadata").
    pub tmd: Vec<u8>,
    place: Place,
    bytes: u64,
}

impl Partition {
    pub fn title(&self) -> u64 {
        u64::from(word(&self.tmd, 0x18C)) << 32 | u64::from(word(&self.tmd, 0x190))
    }

    /// The version of IOS that the title runs on.
    pub fn system(&self) -> u32 {
        word(&self.tmd, 0x188)
    }

    /// Reads from the contents.
    pub fn read(&self, disc: &mut Disc, at: u64, out: &mut [u8]) -> Result<(), String> {
        let end = at.checked_add(out.len() as u64);
        if end.is_none_or(|end| end > self.bytes) {
            return Err("behind the end of the partition".into());
        }
        match (self.place, disc) {
            (Place::Plain(start), disc) => disc.read(start + at, out),
            (Place::Packed(number), Disc::Rvz(disc)) => disc.read_partition(number, at, out),
            _ => return Err("another disc".into()),
        }
        .map_err(|e| e.to_string())
    }
}

fn read(disc: &mut Disc, at: u64, bytes: usize) -> Result<Vec<u8>, String> {
    let mut data = vec![0; bytes];
    disc.read(at, &mut data).map_err(|e| e.to_string())?;
    Ok(data)
}

/// For which country a disc is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Region {
    Japan,
    #[default]
    America,
    Europe,
    Korea,
}

impl Region {
    pub fn of(disc: &mut Disc) -> Self {
        let number = read(disc, REGION, 4).map_or(1, |bytes| word(&bytes, 0));
        match number {
            0 => Self::Japan,
            2 => Self::Europe,
            4 => Self::Korea,
            _ => Self::America,
        }
    }
}

/// All partitions of a disc that can be read.
pub fn partitions(disc: &mut Disc, head: &[u8]) -> Result<Vec<Partition>, String> {
    let mut found = Vec::new();
    let tables = read(disc, TABLES, 0x20)?;
    for table in tables.as_chunks::<8>().0 {
        let (count, at) = (word(table, 0), u64::from(word(table, 4)) << 2);
        if count == 0 {
            continue;
        }
        if count > MOST_PARTITIONS {
            return Err("damaged list of partitions".into());
        }
        let list = read(disc, at, count as usize * 8)?;
        for entry in list.as_chunks::<8>().0 {
            let at = u64::from(word(entry, 0)) << 2;
            found.push(partition(disc, head, at, word(entry, 4))?);
        }
    }
    Ok(found)
}

fn partition(disc: &mut Disc, head: &[u8], at: u64, kind: u32) -> Result<Partition, String> {
    let front = read(disc, at, 0x2C0)?;
    let offset = |field: usize| u64::from(word(&front, field)) << 2;
    let tmd_bytes = word(&front, 0x2A4);
    if tmd_bytes > MOST_TMD_BYTES {
        return Err("damaged partition".into());
    }
    let tmd = read(disc, at + offset(0x2A8), tmd_bytes as usize)?;
    let start = at + offset(0x2B8);
    let place = match disc {
        Disc::Rvz(disc) => disc.partition_at(start).map(Place::Packed),
        // The header says that there are no checksums and no encryption.
        _ => (head.get(0x60..0x62) == Some(&[1, 1])).then_some(Place::Plain(start)),
    };
    Ok(Partition {
        at,
        kind,
        ticket: front[..TICKET_BYTES].to_vec(),
        tmd,
        place: place.ok_or(ENCRYPTED)?,
        bytes: offset(0x2BC),
    })
}

/// What an open partition is to the drive: its number, or none.
#[derive(Default, Clone, Copy, Debug)]
pub struct Chosen {
    pub there: bool,
    pub number: u32,
}

state_fields!(Chosen: there, number);

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// An image with one partition for a game, which holds the word 7 and little else.
    fn image(decrypted: bool) -> Vec<u8> {
        let mut data = vec![0u8; 0x6_0000];
        let mut put =
            |at: usize, value: u32| data[at..at + 4].copy_from_slice(&value.to_be_bytes());
        put(0x18, WII);
        put(TABLES as usize, 1);
        put(TABLES as usize + 4, 0x4_0020 >> 2);
        put(0x4_0020, 0x5_0000 >> 2);
        put(0x5_0000 + 0x2A4, 0x1E4);
        put(0x5_0000 + 0x2A8, 0x2C0 >> 2);
        put(0x5_0000 + 0x2B8, 0x8000 >> 2);
        put(0x5_0000 + 0x2BC, 0x100 >> 2);
        put(0x5_0000 + 0x2C0 + 0x188, 58);
        put(0x5_8000, 7);
        if decrypted {
            data[0x60..0x62].fill(1);
        }
        data
    }

    fn open(data: &[u8], name: &str) -> (Disc, std::path::PathBuf) {
        let name = format!("nostyra-wii-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let made = std::fs::File::create(&path).and_then(|mut file| file.write_all(data));
        made.expect("a temporary file");
        (Disc::open(&path).expect("an image"), path)
    }

    #[test]
    fn only_decrypted_discs_are_read() {
        let (mut disc, path) = open(&image(true), "plain.iso");
        let found = partitions(&mut disc, &image(true)[..0x62]).expect("a partition");
        assert_eq!((found.len(), found[0].system()), (1, 58));
        let mut start = [0; 4];
        assert!(found[0].read(&mut disc, 0, &mut start).is_ok());
        assert_eq!(start, [0, 0, 0, 7]);
        assert!(found[0].read(&mut disc, 0xFE, &mut start).is_err());
        let _ = std::fs::remove_file(path);

        let (_, path) = open(&image(false), "secret.iso");
        let error = crate::wii::start(&path, None, false).err();
        assert_eq!(error.as_deref(), Some(ENCRYPTED));
        let _ = std::fs::remove_file(path);

        let (_, path) = open(&[&b"WBFS"[..], &[0; 0x200]].concat(), "disc.iso");
        assert_eq!(
            crate::wii::start(&path, None, false).err().as_deref(),
            Some(ENCRYPTED)
        );
        let _ = std::fs::remove_file(path);
    }

    /// A disc of two layers, in a file that leaves out what is empty.
    #[test]
    fn the_second_layer_is_read() {
        const BLOCK: u64 = 0x20_0000;
        const LAST: u64 = 0x1_FB4E_0000 / BLOCK - 1;
        let mut first = image(true);
        // The partition reaches to the end of the disc.
        let bytes = (LAST + 1) * BLOCK - 0x5_8000;
        first[0x5_02BC..0x5_02C0].copy_from_slice(&((bytes >> 2) as u32).to_be_bytes());
        first.resize(BLOCK as usize, 0);
        let mut file = b"CISO".to_vec();
        file.extend((BLOCK as u32).to_le_bytes());
        file.resize(0x8000, 0);
        // The first layer ends at 0x1_1830_0000.
        let used = [0, 0x1_1840_0000 / BLOCK, LAST];
        for block in used {
            file[8 + block as usize] = 1;
        }
        file.extend(&first);
        for number in 1..used.len() as u8 {
            file.extend(vec![number; BLOCK as usize]);
        }
        let (mut disc, path) = open(&file, "layers.ciso");
        let found = partitions(&mut disc, &first[..0x62]).expect("a partition");
        let mut read = |at: u64| {
            let mut data = [9; 4];
            found[0]
                .read(&mut disc, at - 0x5_8000, &mut data)
                .map(|()| data)
        };
        assert_eq!(read(used[1] * BLOCK), Ok([1; 4]));
        assert_eq!(read((LAST + 1) * BLOCK - 4), Ok([2; 4]));
        assert_eq!(read(LAST * BLOCK - 2), Ok([0, 0, 2, 2]));
        assert!(read((LAST + 1) * BLOCK).is_err());
        let _ = std::fs::remove_file(path);
    }
}
