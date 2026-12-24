//! What a 7800 cartridge is made of: from the header that collectors put in front of the
//! file, or from the program if there is none.

const KIB: usize = 1024;
const HEADER: usize = 128;
const MAGIC: &[u8] = b"ATARI7800";

/// Bits of the header's cartridge type.
mod kind {
    pub const POKEY_4000: u16 = 1 << 0;
    pub const SUPER_GAME: u16 = 1 << 1;
    pub const RAM_4000: u16 = 1 << 2;
    pub const ROM_4000: u16 = 1 << 3;
    pub const BANK_6_4000: u16 = 1 << 4;
    pub const BANKED_RAM: u16 = 1 << 5;
    pub const POKEY_450: u16 = 1 << 6;
    pub const MIRRORED_RAM: u16 = 1 << 7;
    /// Activision's and Absolute's boards: which is which differs between files.
    pub const ACTIVISION_OR_ABSOLUTE: u16 = 3 << 8;
    pub const POKEY_440: u16 = 1 << 10;
    pub const SOUPER: u16 = 1 << 12;
    pub const BANKSETS: u16 = 1 << 13;
    pub const HALT_RAM: u16 = 1 << 14;
    pub const POKEY_800: u16 = 1 << 15;
}

/// How the program is switched into the addresses from $4000 on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    /// Not at all; it ends at $FFFF.
    Flat,
    /// 16 KiB at $8000 can be chosen by writing there, the last 16 KiB are at $C000.
    SuperGame,
    /// 16 KiB at $A000, chosen by writing to $FF80-$FF87.
    Activision,
    /// 16 KiB at $4000, chosen by writing to $8000.
    Absolute,
}

/// What a cartridge with a [`Board::SuperGame`] or a small one has at $4000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Low {
    Nothing,
    /// The last but one 16 KiB of the program.
    LastButOne,
    /// 16 KiB of the program that come before the first bank.
    Extra,
    Ram,
    /// Twice 16 KiB, chosen together with the bank.
    BankedRam,
    /// 8 KiB, which show twice.
    MirroredRam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub board: Board,
    pub low: Low,
    /// Where the sound chip is, if there is one.
    pub pokey: Option<u16>,
    /// `None` if the file does not say.
    pub is_pal: Option<bool>,
}

fn has_header(file: &[u8]) -> bool {
    file.len() > HEADER && file[1..].starts_with(MAGIC)
}

/// Whether a file that could be for either console is for the 7800. Its cartridges are signed,
/// and the last bytes say how much of them the signature is about.
pub fn is_for_7800(file: &[u8]) -> bool {
    if has_header(file) {
        return true;
    }
    let Some(&[region, start, ..]) = file.last_chunk::<8>() else {
        return false;
    };
    // The first 4 KiB with a signature; it cannot begin before the program does.
    let first = usize::from(start >> 4) * 4 * KIB;
    file.len().is_multiple_of(4 * KIB)
        && region == 0xFF
        && matches!(start & 0xF, 3 | 7)
        && first >= (64 * KIB).saturating_sub(file.len()).max(16 * KIB)
}

/// The program and how it is laid out; `None` if this core does not know such cartridges.
pub fn parse(file: &[u8]) -> Option<(&[u8], Layout)> {
    let (rom, layout) = if has_header(file) {
        let rom = &file[HEADER..];
        (rom, from_header(&file[..HEADER], rom.len())?)
    } else {
        (file, from_program(file))
    };
    let fits = match layout.board {
        Board::Flat => (4 * KIB..=52 * KIB).contains(&rom.len()),
        Board::SuperGame => rom.len() > 32 * KIB && rom.len() <= 1024 * KIB,
        Board::Activision => rom.len() == 128 * KIB,
        Board::Absolute => rom.len() == 64 * KIB,
    };
    (fits && rom.len().is_multiple_of(KIB)).then_some((rom, layout))
}

fn from_header(header: &[u8], size: usize) -> Option<Layout> {
    let bits = u16::from_be_bytes([header[53], header[54]]);
    let has = |bit: u16| bits & bit != 0;
    if has(kind::SOUPER) || has(kind::BANKSETS) || has(kind::HALT_RAM) {
        return None;
    }
    let board = if has(kind::ACTIVISION_OR_ABSOLUTE) {
        if size == 64 * KIB {
            Board::Absolute
        } else {
            Board::Activision
        }
    } else if has(kind::SUPER_GAME) || size > 52 * KIB {
        Board::SuperGame
    } else {
        Board::Flat
    };
    let low = if has(kind::BANKED_RAM) {
        Low::BankedRam
    } else if has(kind::RAM_4000) {
        Low::Ram
    } else if has(kind::MIRRORED_RAM) {
        Low::MirroredRam
    } else if board != Board::SuperGame {
        Low::Nothing
    } else if has(kind::ROM_4000) {
        Low::Extra
    } else if has(kind::BANK_6_4000) {
        Low::LastButOne
    } else {
        Low::Nothing
    };
    let pokey = [
        (kind::POKEY_4000, 0x4000),
        (kind::POKEY_450, 0x450),
        (kind::POKEY_440, 0x440),
        (kind::POKEY_800, 0x800),
    ]
    .into_iter()
    .find_map(|(bit, address)| has(bit).then_some(address));
    Some(Layout {
        board,
        low,
        pokey,
        is_pal: Some(header[57] & 1 != 0),
    })
}

/// Stores to an address, with or without an index.
fn stores(rom: &[u8], wanted: impl Fn(u16) -> bool) -> usize {
    rom.windows(3)
        .filter(|code| {
            matches!(code[0], 0x8C | 0x8D | 0x8E | 0x99 | 0x9D)
                && wanted(u16::from_le_bytes([code[1], code[2]]))
        })
        .count()
}

fn from_program(rom: &[u8]) -> Layout {
    let size = rom.len();
    let board = match size / KIB {
        0..=52 => Board::Flat,
        64 => Board::Absolute,
        128 if stores(rom, |at| (0xFF80..0xFF88).contains(&at)) > 2 => Board::Activision,
        _ => Board::SuperGame,
    };
    // Its volume registers, and the one that switches it on.
    let is_volume = |at: u16| matches!(at, 0x4001 | 0x4003 | 0x4005 | 0x4007);
    let has_pokey = size <= 32 * KIB || board == Board::SuperGame;
    let has_pokey = has_pokey
        && stores(rom, |at| at == 0x400F) > 0
        && stores(rom, |at| is_volume(at) || at == 0x4000) > 0;
    let low = match board {
        Board::SuperGame if (size / (16 * KIB)) % 2 == 1 => Low::Extra,
        _ if has_pokey => Low::Nothing,
        Board::SuperGame if stores(rom, |at| (0x4000..0x8000).contains(&at)) > size / 0x4000 => {
            Low::Ram
        }
        Board::SuperGame => Low::LastButOne,
        _ => Low::Nothing,
    };
    Layout {
        board,
        low,
        pokey: has_pokey.then_some(0x4000),
        is_pal: None,
    }
}
