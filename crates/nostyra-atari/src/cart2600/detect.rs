//! Files say nothing about the kind of cartridge, but the program inside does: it touches the
//! addresses that switch its banks.

use super::Scheme;

const KIB: usize = 1024;

/// Instructions that read or write a whole address, and the same with an index added to it.
/// Jumps do not count: programs may well go on right next to the addresses that switch.
const ABSOLUTE: &[u8] = &[
    0x0C, 0x0D, 0x2C, 0x2D, 0x4D, 0x6D, 0x8C, 0x8D, 0x8E, 0xAC, 0xAD, 0xAE, 0xCC, 0xCD, 0xCE, 0xEC,
    0xED, 0xEE,
];
const INDEXED: &[u8] = &[
    0x1D, 0x19, 0x3D, 0x39, 0x5D, 0x59, 0x99, 0x9D, 0xB9, 0xBC, 0xBD, 0xBE, 0xD9, 0xDD, 0x1C, 0x3C,
];
const STORES: &[u8] = &[0x8C, 0x8D, 0x8E, 0x99, 0x9D];

/// What is known about a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Known(Scheme),
    /// The usual kind for this size, but nothing in the program shows it.
    Guess(Scheme),
    Unknown,
}

/// How often one of the instructions has an address that `wanted` accepts.
fn count(rom: &[u8], opcodes: &[u8], wanted: impl Fn(u16) -> bool) -> usize {
    rom.windows(3)
        .filter(|code| {
            opcodes.contains(&code[0]) && wanted(u16::from_le_bytes([code[1], code[2]]) & 0x1FFF)
        })
        .count()
}

/// Touches of the cartridge's addresses `0x1000 + first` to `0x1000 + last`.
fn touches(rom: &[u8], first: u16, last: u16) -> usize {
    let wanted = |address: u16| (0x1000 + first..=0x1000 + last).contains(&address);
    // An index usually starts at the first one.
    count(rom, ABSOLUTE, wanted) + count(rom, INDEXED, |address| address == 0x1000 + first)
}

fn contains(rom: &[u8], bytes: &[u8]) -> bool {
    rom.windows(bytes.len()).any(|part| part == bytes)
}

/// Whether `size` bytes of RAM are in front of every bank: files then have the same twice
/// there, once for the addresses to write to and once for those to read from.
fn has_ram(rom: &[u8], size: usize) -> bool {
    let twice = rom.chunks(4 * KIB).all(|bank| {
        let (write, read) = bank[..2 * size].split_at(size);
        write == read
    });
    // Nothing but filling could also be the end of the program.
    let filled = rom.chunks(4 * KIB).all(|bank| {
        let bytes = &bank[..2 * size];
        bytes.iter().all(|&byte| byte == bytes[0])
    });
    let area = 0x1000..0x1000 + size as u16;
    twice && (!filled || count(rom, STORES, |address| area.contains(&address)) > 0)
}

/// Cartridges with a processor of their own, which this core does not have.
fn has_processor(rom: &[u8]) -> bool {
    [&b"DPC+"[..], b"CDF", b"BUS\0", b"PLUSROM"]
        .iter()
        .any(|&name| rom.windows(name.len()).filter(|part| *part == name).count() > 1)
}

/// The makers of these cartridges asked for their name near the end of the file.
fn named(rom: &[u8]) -> Option<Scheme> {
    let end = &rom[rom.len() - 8..][..4];
    [false, true].into_iter().find_map(|ram| {
        [
            (Scheme::Ef { ram }, [b"EFEF", b"EFSC"]),
            (Scheme::Df { ram }, [b"DFDF", b"DFSC"]),
            (Scheme::Bf { ram }, [b"BFBF", b"BFSC"]),
        ]
        .into_iter()
        .find_map(|(scheme, names)| (end == names[usize::from(ram)]).then_some(scheme))
    })
}

/// Stores to `$3F` select a bank, those to `$3E` RAM.
fn tiger(rom: &[u8]) -> Option<Scheme> {
    let stores = |to: u8| {
        rom.windows(2)
            .filter(|code| matches!(code[0], 0x84..=0x86) && code[1] == to)
            .count()
    };
    if contains(rom, b"TJ3E") || stores(0x3F) < 2 {
        None
    } else if stores(0x3E) > 0 {
        Some(Scheme::TigerRam)
    } else {
        Some(Scheme::Tiger)
    }
}

pub fn detect(rom: &[u8]) -> Verdict {
    use Scheme::*;
    use Verdict::*;

    let ram = |rom| has_ram(rom, 0x80);
    let either = |evidence: usize, scheme| {
        if evidence > 0 {
            Known(scheme)
        } else {
            Guess(scheme)
        }
    };
    if has_processor(rom) {
        return Unknown;
    }
    match rom.len() {
        0x800 | 0x1000 if is_commavid(rom) => Known(Cv),
        0x800 => Known(Plain),
        0x1000 if ram(rom) && count(rom, STORES, |at| (0x1000..0x1080).contains(&at)) > 0 => {
            Known(PlainRam)
        }
        0x1000 => Known(Plain),
        0x2000 => detect_8k(rom),
        // The graphics are 2 KiB; what follows is of no use.
        0x2800..=0x2900 => Known(Dpc),
        0x3000 => either(touches(rom, 0xFF8, 0xFFA), Fa),
        0x4000 => {
            let atari = touches(rom, 0xFF6, 0xFF9);
            if ram(rom) {
                either(atari, F6 { ram: true })
            } else if touches(rom, 0xFE0, 0xFEB) > 2 * atari {
                Known(E7)
            } else {
                tiger(rom).map_or_else(|| either(atari, F6 { ram: false }), Known)
            }
        }
        0x8000 => {
            let atari = touches(rom, 0xFF4, 0xFFB);
            if ram(rom) {
                either(atari, F4 { ram: true })
            } else {
                tiger(rom).map_or_else(|| either(atari, F4 { ram: false }), Known)
            }
        }
        // Files this large hold so much data that something in it looks like anything.
        0x1_0000 => {
            if let Some(scheme) = named(rom) {
                Known(scheme)
            } else if touches(rom, 0xFE0, 0xFE0) > 0 {
                Known(Ef { ram: ram(rom) })
            } else if let Some(scheme) = tiger(rom) {
                Known(scheme)
            } else if touches(rom, 0xFF0, 0xFF0) > 0 {
                Known(Megaboy)
            } else {
                Unknown
            }
        }
        0x2_0000 | 0x4_0000 => {
            if let Some(scheme) = named(rom) {
                Known(scheme)
            } else if contains(rom, &[0xAD, 0, 8]) || contains(rom, &[0xBD, 0, 8]) {
                Known(Superbank)
            } else {
                tiger(rom).map_or(Unknown, Known)
            }
        }
        size if size.is_multiple_of(0x800) && size <= 512 * KIB => {
            tiger(rom).map_or(Unknown, Known)
        }
        _ => Unknown,
    }
}

/// Clears or fills the RAM with stores to where it is written.
fn is_commavid(rom: &[u8]) -> bool {
    let rom = &rom[rom.len() - 0x800..];
    let base = |at: u16| (0x13FF..=0x1700).contains(&at);
    count(rom, &[0x99, 0x9D], base) > 0
        && count(rom, STORES, |at| (0x1000..0x13FF).contains(&at)) == 0
        && !touches_program(rom)
}

/// Whether the program jumps to where a Commavid cartridge has its RAM.
fn touches_program(rom: &[u8]) -> bool {
    count(rom, &[0x20, 0x4C], |at| (0x1000..0x1800).contains(&at)) > 0
}

fn detect_8k(rom: &[u8]) -> Verdict {
    use Scheme::*;
    use Verdict::*;

    let atari = touches(rom, 0xFF8, 0xFF9);
    if has_ram(rom, 0x80) && atari > 0 {
        return Known(F8 { ram: true });
    }
    if touches(rom, 0xFE0, 0xFF7) > 2 * atari {
        return Known(E0);
    }
    if atari > 0 {
        return Known(F8 { ram: false });
    }
    if let Some(scheme) = tiger(rom) {
        return Known(scheme);
    }
    // Each bank has an address of its own, and a game needs both.
    let all = [ABSOLUTE, INDEXED].concat();
    let both = |a: u16, b: u16| [a, b].iter().all(|&at| count(rom, &all, |x| x == at) > 0);
    if both(0x800, 0x840) {
        return Known(Econo);
    }
    if both(0x220, 0x240) || both(0x2A0, 0x2C0) || contains(rom, &[0xBD, 0x1F, 0x02]) {
        return Known(Ua);
    }
    // Reads the setting's address and goes on there.
    if contains(rom, &[0xA5, 0x39, 0x4C]) {
        return Known(Wickstead);
    }
    // Calls into both halves.
    let calls = |high: u8| {
        rom.windows(3)
            .filter(|code| code[0] == 0x20 && code[2] & 0xF0 == high)
            .count()
    };
    if calls(0xD0) > 0 && calls(0xF0) > 0 {
        return Known(Fe);
    }
    Guess(F8 { ram: false })
}
