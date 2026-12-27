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

pub const ENCRYPTED: &str = "This Wii disc is encrypted, and Nostyra has no key for it. \
     Convert the disc to RVZ with Dolphin and open that file.";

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
