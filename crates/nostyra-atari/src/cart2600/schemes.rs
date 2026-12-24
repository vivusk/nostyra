//! How each kind of cartridge switches its banks.

use super::Cart;

/// Kinds of cartridges, by the names collectors gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scheme {
    /// 2 or 4 KiB without banks.
    Plain,
    /// 4 KiB with 128 bytes of RAM.
    PlainRam,
    /// Commavid: 2 KiB and 1 KiB of RAM.
    Cv,
    /// Atari's: 8, 16 and 32 KiB, `ram` for those with 128 bytes of it.
    F8 {
        ram: bool,
    },
    F6 {
        ram: bool,
    },
    F4 {
        ram: bool,
    },
    /// CBS: 12 KiB with 256 bytes of RAM.
    Fa,
    /// Parker Brothers: 8 KiB, three of four parts can be switched.
    E0,
    /// M-Network: 16 KiB and 2 KiB of RAM.
    E7,
    /// Activision: 8 KiB, follows the calls and returns of the program.
    Fe,
    /// Tigervision, up to 512 KiB, and the same with RAM.
    Tiger,
    TigerRam,
    /// Pitfall II, with a chip that fetches graphics and makes music.
    Dpc,
    /// UA Limited, and the one of some Brazilian cartridges.
    Ua,
    /// Econobanking.
    Econo,
    /// Wickstead Design: 8 KiB in parts of 1 KiB, eight ways to arrange them, and 64 bytes of
    /// RAM.
    Wickstead,
    /// Dynacom Megaboy: 64 KiB, each touch goes on to the next bank.
    Megaboy,
    /// 64, 128 and 256 KiB of the kind of F4.
    Ef {
        ram: bool,
    },
    Df {
        ram: bool,
    },
    Bf {
        ram: bool,
    },
    /// 128 or 256 KiB, switched by addresses below the cartridge's.
    Superbank,
}

use Scheme::*;

/// Where the parts of a Wickstead Design cartridge come from, for each of eight settings.
const WICKSTEAD: [[u16; 4]; 8] = [
    [0, 0, 1, 3],
    [0, 1, 2, 3],
    [4, 5, 6, 7],
    [7, 4, 2, 3],
    [0, 0, 6, 7],
    [0, 1, 7, 6],
    [2, 3, 4, 5],
    [6, 0, 5, 1],
];

impl Scheme {
    pub(super) fn ram_size(self) -> usize {
        match self {
            PlainRam => 0x80,
            F8 { ram } | F6 { ram } | F4 { ram } | Ef { ram } | Df { ram } | Bf { ram } => {
                usize::from(ram) * 0x80
            }
            Cv => 0x400,
            Fa => 0x100,
            Wickstead => 0x40,
            E7 => 0x800,
            TigerRam => 0x8000,
            _ => 0,
        }
    }

    /// The part of the file that is the program.
    pub(super) fn program(self, rom: &[u8]) -> &[u8] {
        match self {
            Dpc => &rom[..0x2000],
            // Some files have the RAM in front.
            Cv => &rom[rom.len() - 0x800..],
            _ => rom,
        }
    }

    pub(super) fn snoops(self) -> bool {
        matches!(
            self,
            Fe | Tiger | TigerRam | Ua | Econo | Wickstead | Superbank
        )
    }

    /// The first address that switches a bank, and the number of banks of 4 KiB that the
    /// addresses from there on select.
    fn row(self) -> Option<(u16, u16)> {
        Some(match self {
            F8 { .. } => (0xFF8, 2),
            F6 { .. } => (0xFF6, 4),
            F4 { .. } => (0xFF4, 8),
            Fa => (0xFF8, 3),
            Dpc => (0xFF8, 2),
            Ef { .. } => (0xFE0, 16),
            Df { .. } => (0xFC0, 32),
            Bf { .. } => (0xF80, 64),
            _ => return None,
        })
    }

    pub(super) fn first_banks(self, rom_size: usize) -> [u16; 4] {
        match self {
            F8 { .. } | Dpc => [1, 0, 0, 0],
            Fa => [2, 0, 0, 0],
            Ef { .. } | Df { .. } | Bf { .. } => [1, 0, 0, 0],
            E0 => [4, 5, 6, 7],
            Megaboy => [15, 0, 0, 0],
            Superbank => [(rom_size / 0x1000 - 1) as u16, 0, 0, 0],
            _ => [0; 4],
        }
    }

    /// The RAM byte that a touch of this address writes.
    pub(super) fn ram_written_at(self, address: u16, banks: &[u16; 4]) -> Option<usize> {
        let at = usize::from(address);
        let small = |size| (at < size).then_some(at);
        match self {
            PlainRam => small(0x80),
            F8 { ram } | F6 { ram } | F4 { ram } | Ef { ram } | Df { ram } | Bf { ram } if ram => {
                small(0x80)
            }
            Fa => small(0x100),
            // Reads and writes share a page, so both come here.
            Wickstead if at < 0x80 => Some(at % 0x40),
            Cv => (0x400..0x800).contains(&at).then(|| at - 0x400),
            E7 if at < 0x400 && banks[0] == 7 => Some(at),
            E7 if (0x800..0x900).contains(&at) => {
                Some(0x400 + usize::from(banks[1] & 3) * 0x100 + at - 0x800)
            }
            TigerRam if banks[1] != 0 && (0x400..0x800).contains(&at) => {
                Some(usize::from(banks[1] - 1) * 0x400 + at - 0x400)
            }
            _ => None,
        }
    }

    /// An access to a page of the cartridge that is marked special.
    pub(super) fn switch(self, address: u16, _value: Option<u8>, banks: &mut [u16; 4]) {
        if let Some((first, count)) = self.row() {
            if (first..first + count).contains(&address) {
                banks[0] = address - first;
            }
            return;
        }
        match (self, address) {
            (E0, 0xFE0..=0xFF7) => banks[usize::from(address >> 3 & 3)] = address & 7,
            (E7, 0xFE0..=0xFE7) => banks[0] = address & 7,
            (E7, 0xFE8..=0xFEB) => banks[1] = address & 3,
            (Megaboy, 0xFF0) => banks[0] = (banks[0] + 1) & 15,
            _ => {}
        }
    }

    /// An access to an address that is not the cartridge's.
    pub(super) fn snoop(self, address: u16, value: Option<u8>, banks: &mut [u16; 4]) {
        let address = address & 0x1FFF;
        match (self, value) {
            (Tiger, Some(value)) if address < 0x40 => banks[0] = value.into(),
            (TigerRam, Some(value)) if address == 0x3F => (banks[0], banks[1]) = (value.into(), 0),
            (TigerRam, Some(value)) if address == 0x3E => banks[1] = u16::from(value & 0x1F) + 1,
            (Ua, _) => match address & 0x1260 {
                0x220 => banks[0] = 0,
                0x240 => banks[0] = 1,
                _ => {}
            },
            (Econo, _) => match address & 0x1840 {
                0x800 => banks[0] = 0,
                0x840 => banks[0] = 1,
                _ => {}
            },
            (Wickstead, None) if (0x30..0x40).contains(&(address & 0xFF)) => {
                banks[0] = address & 7;
            }
            (Superbank, _) if address & 0x1800 == 0x800 => banks[0] = address & 0x3F,
            _ => {}
        }
    }
}

impl Cart {
    /// Shows the banks.
    pub(super) fn map(&mut self) {
        let bank = usize::from(self.banks[0]);
        match self.scheme {
            Plain | PlainRam | Fe | Ua | Econo | Megaboy | Superbank => {
                self.map_rom(0, 0x1000, bank * 0x1000);
            }
            F8 { .. } | F6 { .. } | F4 { .. } | Fa | Dpc | Ef { .. } | Df { .. } | Bf { .. } => {
                self.map_rom(0, 0x1000, bank * 0x1000);
            }
            Cv => {
                self.map_ram(0, 0x400, 0x400, 0);
                self.map_rom(0x800, 0x800, 0);
            }
            E0 => {
                for (part, bank) in self.banks.into_iter().enumerate() {
                    self.map_rom(part * 0x400, 0x400, usize::from(bank & 7) * 0x400);
                }
            }
            E7 => {
                if bank & 7 == 7 {
                    self.map_ram(0x400, 0, 0x400, 0);
                } else {
                    self.map_rom(0, 0x800, (bank & 7) * 0x800);
                }
                let last = self.rom_size - 0x800;
                self.map_rom(0x800, 0x800, last);
                let part = usize::from(self.banks[1] & 3) * 0x100;
                self.map_ram(0x900, 0x800, 0x100, 0x400 + part);
            }
            Tiger | TigerRam => {
                if self.scheme == TigerRam && self.banks[1] != 0 {
                    let part = usize::from(self.banks[1] - 1) * 0x400;
                    self.map_ram(0, 0x400, 0x400, part);
                } else {
                    self.map_rom(0, 0x800, bank * 0x800);
                }
                self.map_rom(0x800, 0x800, self.rom_size - 0x800);
            }
            Wickstead => {
                for (part, bank) in WICKSTEAD[bank & 7].into_iter().enumerate() {
                    self.map_rom(part * 0x400, 0x400, usize::from(bank) * 0x400);
                }
                self.mark_special(0);
            }
        }
        if matches!(
            self.scheme,
            PlainRam
                | Fa
                | F8 { ram: true }
                | F6 { ram: true }
                | F4 { ram: true }
                | Ef { ram: true }
                | Df { ram: true }
                | Bf { ram: true }
        ) {
            self.map_ram(self.ram_size, 0, self.ram_size, 0);
        }
        if self.scheme == Dpc {
            self.mark_special(0);
        }
        if let Some((first, count)) = self.scheme.row() {
            for address in first..first + count {
                self.mark_special(address.into());
            }
        }
        if matches!(self.scheme, E0 | E7 | Megaboy) {
            self.mark_special(0xF80);
        }
    }
}
