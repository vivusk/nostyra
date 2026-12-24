//! A made-up disc in memory: a data track with files, sound sectors and noise, and two
//! songs. The tests and the WebAssembly harness build the same one.

use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

use content_file_source::{with_source, MemoryFiles};

const RAW: usize = 2352;
/// Sectors of the data track.
pub const DATA: u32 = 240;
/// Sectors of each song.
pub const SONG: u32 = 60;
const PROGRAM: u32 = 20;
const PROGRAM_SECTORS: u32 = 3;
/// From here on every fourth sector is sound; before that everything is noise.
pub const MIXED: u32 = 160;

fn bcd(value: u32) -> u8 {
    (value / 10 * 16 + value % 10) as u8
}

fn both_ways(value: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&value.to_le_bytes());
    bytes[4..].copy_from_slice(&value.to_be_bytes());
    bytes
}

fn entry(name: &[u8], sector: u32, size: u32, is_folder: bool) -> Vec<u8> {
    let length = (33 + name.len()).next_multiple_of(2);
    let mut entry = vec![0; length];
    entry[0] = length as u8;
    entry[2..10].copy_from_slice(&both_ways(sector));
    entry[10..18].copy_from_slice(&both_ways(size));
    entry[25] = u8::from(is_folder) * 2;
    entry[28..32].copy_from_slice(&[1, 0, 0, 1]);
    entry[32] = name.len() as u8;
    entry[33..33 + name.len()].copy_from_slice(name);
    entry
}

/// The disc's program counts at 0x80020000, forever.
fn program() -> Vec<u8> {
    let code = [
        0x3C08_8002,     // lui t0, 0x8002
        0x2529_0001,     // addiu t1, t1, 1
        0x1000_FFFE,     // b -1
        0xAD09_0000_u32, // sw t1, 0(t0)
    ];
    let mut file = vec![0; (PROGRAM_SECTORS * 0x800) as usize];
    file[..8].copy_from_slice(b"PS-X EXE");
    for (at, value) in [
        (0x10, 0x8001_0000),
        (0x18, 0x8001_0000),
        (0x1C, (PROGRAM_SECTORS - 1) * 0x800),
        (0x30, 0x801F_FF00_u32),
    ] {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (bytes, opcode) in file[0x800..].chunks_mut(4).zip(code) {
        bytes.copy_from_slice(&opcode.to_le_bytes());
    }
    file
}

fn noise(seed: &mut u32) -> u8 {
    *seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
    (*seed >> 24) as u8
}

/// The bytes of the disc's one file.
fn image(number: u8) -> Vec<u8> {
    let mut seed = 77 + u32::from(number);
    let mut image = vec![0; (DATA + 2 * SONG) as usize * RAW];
    let settings = b"BOOT = cdrom:\\GO.EXE;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFF00\r\n";
    let mut volume = vec![0; 0x800];
    volume[..7].copy_from_slice(b"\x01CD001\x01");
    volume[8..40].fill(b' ');
    volume[8..19].copy_from_slice(b"PLAYSTATION");
    volume[40..72].fill(b' ');
    volume[40] = b'A' + number;
    volume[80..88].copy_from_slice(&both_ways(DATA));
    volume[128..132].copy_from_slice(&[0, 8, 8, 0]);
    volume[156..190].copy_from_slice(&entry(&[0], 18, 0x800, true));
    let folder = [
        entry(&[0], 18, 0x800, true),
        entry(&[1], 18, 0x800, true),
        entry(b"GO.EXE;1", PROGRAM, PROGRAM_SECTORS * 0x800, false),
        entry(b"SYSTEM.CNF;1", 19, settings.len() as u32, false),
    ]
    .concat();
    let program = program();
    for n in 0..DATA {
        let sector = &mut image[n as usize * RAW..][..RAW];
        sector[1..11].fill(0xFF);
        let frame = n + 150;
        sector[12..16].copy_from_slice(&[
            bcd(frame / 4500),
            bcd(frame / 75 % 60),
            bcd(frame % 75),
            2,
        ]);
        let is_sound = n >= MIXED && n % 4 == 0;
        let kind = if is_sound { 0x64 } else { 8 };
        let subheader = [
            1,
            (n / 4 % 2) as u8,
            kind,
            // Mono and stereo, and both rates.
            u8::from(is_sound) * [0, 1, 4, 5][n as usize / 8 % 4],
        ];
        sector[16..20].copy_from_slice(&subheader);
        sector[20..24].copy_from_slice(&subheader);
        let content = match n {
            16 => &volume[..],
            17 => b"\xFFCD001\x01",
            18 => &folder,
            19 => settings,
            PROGRAM.. if n < PROGRAM + PROGRAM_SECTORS => {
                &program[(n - PROGRAM) as usize * 0x800..][..0x800]
            }
            _ => {
                sector[24..].fill_with(|| noise(&mut seed));
                continue;
            }
        };
        sector[24..24 + content.len()].copy_from_slice(content);
    }
    let songs = &mut image[DATA as usize * RAW..];
    for (i, sample) in songs.chunks_mut(2).enumerate() {
        // Two saws, one per side.
        let wave = (i / 2 * [300, 471][i % 2]) as i16 / 2 + i16::from(noise(&mut seed));
        sample.copy_from_slice(&wave.to_le_bytes());
    }
    image
}

fn files() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    for number in 0..2 {
        let sheet = format!(
            "FILE \"{number}\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n  \
             TRACK 02 AUDIO\n    INDEX 00 00:03:15\n    INDEX 01 00:03:30\n  \
             TRACK 03 AUDIO\n    INDEX 01 00:04:00\n"
        );
        files.insert(format!("discs/{number}"), image(number));
        files.insert(format!("discs/{number}.cue"), sheet.into_bytes());
    }
    // The first one once more, with nothing but its data track.
    let sheet = "FILE \"0\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n";
    files.insert("discs/alone.cue", sheet.as_bytes().to_vec());
    files.insert("discs/bare.bin", image(0));
    files.insert("discs/all.m3u", b"0.cue\n1.cue\n".to_vec());
    files
}

/// Opens a list of two such discs.
pub fn with_discs<R>(open: impl FnOnce(&Path) -> R) -> R {
    static FILES: OnceLock<MemoryFiles> = OnceLock::new();
    let files = FILES.get_or_init(files).clone();
    with_source(Rc::new(files), || open(Path::new("discs/all.m3u")))
}

/// Opens the first disc with its files changed by `damage`: the image and the cue sheet.
#[cfg(test)]
pub fn with_damage<R>(
    damage: impl FnOnce(&mut Vec<u8>, &mut Vec<u8>),
    open: impl FnOnce(&Path) -> R,
) -> R {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    let mut image = IMAGE.get_or_init(|| image(0)).clone();
    let mut sheet = b"FILE \"0\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n  \
        TRACK 02 AUDIO\n    INDEX 00 00:03:15\n    INDEX 01 00:03:30\n"
        .to_vec();
    damage(&mut image, &mut sheet);
    let mut files = MemoryFiles::new();
    files.insert("discs/0", image);
    files.insert("discs/0.cue", sheet);
    with_source(Rc::new(files), || open(Path::new("discs/0.cue")))
}
