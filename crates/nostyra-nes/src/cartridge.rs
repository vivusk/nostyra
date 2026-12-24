//! Reads `.nes` files: the iNES header and its successor NES 2.0.

const HEADER: usize = 16;
const PRG_UNIT: usize = 0x4000;
const CHR_UNIT: usize = 0x2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Ntsc,
    Pal,
    /// Famicom clones with PAL video that run NTSC games.
    Dendy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirroring {
    Horizontal,
    Vertical,
    /// The cartridge brings two more nametables.
    FourScreen,
}

pub struct Cartridge<'a> {
    pub prg: &'a [u8],
    /// Empty if the cartridge has CHR RAM.
    pub chr: &'a [u8],
    pub mapper: u16,
    pub submapper: u8,
    pub mirroring: Mirroring,
    pub battery: bool,
    pub region: Region,
    /// Bytes of RAM that the battery keeps, and of RAM that it does not. `None` if the
    /// header cannot tell (iNES).
    pub ram: Option<(usize, usize)>,
    pub chr_ram: usize,
}

impl<'a> Cartridge<'a> {
    /// `None` if this is not a complete game in a known format. `path` helps to tell the
    /// region of a file with an old header.
    pub fn parse(file: &'a [u8], path: Option<&str>) -> Option<Self> {
        let header: &[u8; HEADER] = file.first_chunk()?;
        if header[..4] != *b"NES\x1A" {
            return None;
        }
        let nes2 = header[7] & 0x0C == 0x08;
        // Old tools wrote their name over the end of the header: only trust bytes 7 to 15 if
        // the ones that have to be zero are.
        let clean = nes2 || header[12..].iter().all(|&byte| byte == 0);
        let high = |index: usize| if clean { header[index] } else { 0 };
        let size = |low: u8, high: u8, unit: usize| match high {
            0xF => (1usize << (low >> 2).min(30)).checked_mul(usize::from(low & 3) * 2 + 1),
            _ => Some((usize::from(high) << 8 | usize::from(low)) * unit),
        };
        let sizes = if nes2 { header[9] } else { 0 };
        let mut prg_size = size(header[4], sizes & 0xF, PRG_UNIT)?;
        if prg_size == 0 && !nes2 {
            prg_size = 256 * PRG_UNIT;
        }
        let chr_size = size(header[5], sizes >> 4, CHR_UNIT)?;
        // Not games for the console as it was sold: arcade boards and other hardware, and dumps
        // that a copier changed and gave a program of its own (a "trainer").
        let changed = header[6] & 4 != 0;
        if changed || matches!(high(7) & 3, 1 | 3) {
            return None;
        }
        let rest = &file[HEADER..];
        // Dumps are sometimes a little short; a missing CHR ROM would only show garbage.
        if prg_size == 0 || rest.len() < prg_size {
            return None;
        }
        let (prg, rest) = rest.split_at(prg_size);
        let chr = rest.get(..chr_size)?;
        let shifted = |nibble: u8| if nibble == 0 { 0 } else { 64usize << nibble };
        let battery = header[6] & 2 != 0;
        let chr_ram = match () {
            () if nes2 => shifted(header[11] & 0xF) + shifted(header[11] >> 4),
            () if chr_size == 0 => CHR_UNIT,
            () => 0,
        };
        Some(Self {
            prg,
            chr,
            mapper: u16::from(header[6] >> 4 | high(7) & 0xF0)
                | if nes2 {
                    u16::from(header[8] & 0xF) << 8
                } else {
                    0
                },
            submapper: if nes2 { header[8] >> 4 } else { 0 },
            mirroring: match header[6] & 9 {
                0 => Mirroring::Horizontal,
                1 => Mirroring::Vertical,
                _ => Mirroring::FourScreen,
            },
            battery,
            region: match header[12] & 3 {
                1 if nes2 => Region::Pal,
                3 if nes2 => Region::Dendy,
                _ if nes2 => Region::Ntsc,
                _ if high(9) & 1 != 0 || path.is_some_and(names_pal_region) => Region::Pal,
                _ => Region::Ntsc,
            },
            ram: nes2.then(|| (shifted(header[10] >> 4), shifted(header[10] & 0xF))),
            chr_ram: if chr_size == 0 {
                chr_ram.max(CHR_UNIT)
            } else {
                chr_ram
            },
        })
    }
}

/// Whether the file name says in brackets that the game is for PAL consoles only, as in
/// `Elite (Europe).nes` or `Elite (E).nes`: the usual header has no reliable place for it.
fn names_pal_region(path: &str) -> bool {
    const PAL: [&str; 17] = [
        "Europe",
        "E",
        "PAL",
        "Germany",
        "G",
        "France",
        "F",
        "Spain",
        "S",
        "Italy",
        "I",
        "Sweden",
        "Sw",
        "Scandinavia",
        "Australia",
        "A",
        "United Kingdom",
    ];
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.split('(').skip(1).any(|part| {
        let tag = part.split(')').next().unwrap_or(part);
        tag.split(',').all(|region| PAL.contains(&region.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(header: [u8; 12]) -> Vec<u8> {
        let mut file = b"NES\x1A".to_vec();
        file.extend(header);
        file.resize(HEADER + 0x1_0000, 0);
        file
    }

    #[test]
    fn reads_both_headers() {
        let old = file([2, 1, 0x13, 0x40, 0, 0, 0, 0, 0, 0, 0, 0]);
        let cart = Cartridge::parse(&old, None).unwrap();
        assert_eq!((cart.prg.len(), cart.chr.len()), (0x8000, 0x2000));
        assert_eq!((cart.mapper, cart.battery), (0x41, true));
        assert_eq!(cart.mirroring, Mirroring::Vertical);
        assert_eq!((cart.ram, cart.chr_ram), (None, 0));

        let new = file([2, 0, 0x50, 0x08, 0x31, 0, 0x70, 0x07, 1, 0, 0, 0]);
        let cart = Cartridge::parse(&new, None).unwrap();
        assert_eq!((cart.mapper, cart.submapper), (0x105, 3));
        assert_eq!((cart.ram, cart.chr_ram), (Some((0x2000, 0)), 0x2000));
        assert_eq!(cart.region, Region::Pal);
    }

    #[test]
    fn ignores_a_name_written_over_the_header() {
        let mut old = file([
            1, 1, 0x10, b'D', b'i', b's', b'k', b'D', b'u', b'd', b'e', b'!',
        ]);
        assert_eq!(Cartridge::parse(&old, None).unwrap().mapper, 1);
        old.truncate(HEADER + 0x4000);
        assert!(Cartridge::parse(&old, None).is_none(), "CHR is missing");
        let arcade = file([2, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        let trainer = file([2, 1, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(Cartridge::parse(&arcade, None).is_none());
        assert!(Cartridge::parse(&trainer, None).is_none());
        assert!(Cartridge::parse(b"NES\x1A", None).is_none());
        assert!(Cartridge::parse(&[0; 100], None).is_none());
    }

    #[test]
    fn tells_pal_games_by_name() {
        for (name, pal) in [
            ("/roms (E)/Elite.nes", false),
            ("Elite (Europe).nes", true),
            ("Elite (E) [!].nes", true),
            ("Elite (France, Germany) (Rev 1).nes", true),
            ("Elite (USA, Europe).nes", false),
            ("Elite (World).nes", false),
            ("Elite (U).nes", false),
        ] {
            assert_eq!(names_pal_region(name), pal, "{name}");
        }
    }
}
