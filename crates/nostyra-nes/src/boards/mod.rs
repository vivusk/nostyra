//! Cartridge boards ("mappers"): registers that decide which banks the CPU and the PPU see.

use nostyra_core_kit::StateItem;

use crate::banks::Banks;
use crate::cartridge::Cartridge;
use crate::ppu::Ppu;

mod bandai;
mod eeprom;
mod fme7;
mod irem;
mod jaleco;
mod latches;
mod mmc1;
mod mmc2;
mod mmc3;
mod mmc5;
mod mmc6;
mod multicarts;
mod namco108;
mod namco163;
mod rambo1;
mod small;
mod sunsoft;
mod taito;
mod vrc13;
mod vrc24;
mod vrc67;
mod vrc_irq;

pub use vrc67::swap_lines;

/// What makes a board's interrupt come closer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    None,
    /// CPU cycles.
    Cycles,
    /// Rises of the PPU's address line 12.
    Rises,
    /// Lines of the picture that the PPU begins with rendering on.
    Lines,
}

/// The board of the game in the console. As a `StateItem` it holds all its registers.
pub trait Board: StateItem + Send {
    /// The CPU wrote to 0x4020 or above, and not simply to RAM. The new registers show in
    /// `banks`, which the console asks for next. `again`: this is the second of the two
    /// writes in a row that read-modify-write instructions make.
    fn write(&mut self, address: u16, value: u8, again: bool);

    /// Whether a write to ROM gets the bits it has in common with the ROM there.
    fn has_conflicts(&self) -> bool {
        false
    }

    /// What the CPU reads where nothing else is, from 0x4020 on.
    fn read(&mut self, _address: u16) -> Option<u8> {
        None
    }

    /// Puts what the registers select into `banks`, which may hold anything that earlier
    /// calls left there.
    fn banks(&self, banks: &mut Banks);

    /// The state was loaded and may be damaged. `banks` is asked again next.
    fn repair(&mut self) {}

    /// RAM inside one of the chips that the battery keeps, instead of RAM of its own.
    fn chip_ram(&mut self) -> Option<&mut [u8]> {
        None
    }

    /// How the board counts. May change with a write.
    fn timer(&self) -> Timer {
        Timer::None
    }

    /// Time passes: cycles, rises or lines.
    fn count(&mut self, _steps: u32) {}

    /// The last line of the picture is over.
    fn picture_over(&mut self) {}

    /// How many steps from now the interrupt line goes down, if nothing is written.
    fn steps_to_irq(&self) -> Option<u32> {
        None
    }

    fn irq(&self) -> bool {
        false
    }

    /// Cycles from the step that causes the interrupt until the CPU can see it.
    fn irq_delay(&self) -> i32 {
        0
    }

    /// Whether the board has to be asked with `ppu_access` first, and told of writes to the
    /// PPU's first two registers.
    fn wants_ppu(&self) -> bool {
        false
    }

    /// The MMC5 looks at the PPU itself. The PPU is up to date; `None` for other boards.
    fn ppu_access(&mut self, _access: PpuAccess, _ppu: &mut Ppu) -> Option<u8> {
        None
    }
}

/// Accesses that a board with a view of the PPU gets with it.
#[derive(Clone, Copy, Debug)]
pub enum PpuAccess {
    Read(u16),
    Write(u16, u8),
}

/// Bytes of RAM in the Namco 163's sound chip.
const SOUND_RAM: usize = 128;

/// Where in what the battery keeps a copy of the sound chip's RAM goes, if the game may save
/// there.
pub fn sound_ram_copy(cart: &Cartridge<'_>) -> Option<usize> {
    let size = ram_sizes(cart).0;
    (cart.mapper == 19 && size % 0x2000 == SOUND_RAM).then(|| size - SOUND_RAM)
}

/// The most RAM a cartridge can have. No board known here selects more than eight banks.
pub const MAX_RAM: usize = 0x1_0000;

/// Bytes of cartridge RAM with and without battery. What a chip has inside is not counted.
pub fn ram_sizes(cart: &Cartridge<'_>) -> (usize, usize) {
    const USUAL: usize = 0x2000;
    match (cart.mapper, cart.ram) {
        // Their registers take the place of the RAM, or their RAM is inside a chip.
        (16 | 22 | 38 | 80 | 86 | 87 | 101 | 140 | 159 | 184 | 207, _) => (0, 0),
        (4, _) if cart.submapper == 1 => (0, 0),
        (82, _) => (0x1400, 0),
        // Several games save in the sound chip and have no RAM. Old headers do not say so.
        (19, None) if cart.battery => (USUAL + SOUND_RAM, 0),
        (19, Some((0..=SOUND_RAM, 0))) if cart.battery => (SOUND_RAM, 0),
        (_, Some(sizes)) => sizes,
        // The size is not known: as much as the chip can have.
        (5, None) if cart.battery => (0x1_0000, 0),
        (5, None) => (0, 0x1_0000),
        (69, None) if cart.battery => (0x8000, 0),
        (69, None) => (0, 0x8000),
        (_, None) if cart.battery => (USUAL, 0),
        (_, None) => (0, USUAL),
    }
}

/// Bytes of CHR RAM, which old headers do not mention if there is ROM as well.
pub fn chr_ram_size(cart: &Cartridge<'_>) -> usize {
    let at_least = match cart.mapper {
        13 => 0x4000,
        119 => 0x2000,
        192 => 0x1000,
        74 | 191 | 194 => 0x800,
        _ => 0,
    };
    cart.chr_ram.max(at_least)
}

/// `None` for boards this core does not know: better no game than a broken one.
pub fn board(cart: &Cartridge<'_>) -> Option<Box<dyn Board>> {
    Some(match cart.mapper {
        1 | 155 => Box::new(mmc1::Mmc1::new(cart)),
        // Old headers do not tell it from the MMC3.
        4 if cart.submapper == 1 => Box::new(mmc6::Mmc6::new(cart)),
        4 | 37 | 44 | 47 | 74 | 118 | 119 | 191 | 192 | 194 | 245 => {
            Box::new(mmc3::Mmc3::new(cart))
        }
        5 => Box::new(mmc5::Mmc5::default()),
        9 | 10 => Box::new(mmc2::Mmc2::new(cart)),
        16 | 153 | 159 => Box::new(bandai::Bandai::new(cart)),
        18 => Box::new(jaleco::Ss88006::default()),
        19 | 210 => Box::new(namco163::Namco163::new(cart)),
        21 | 22 | 23 | 25 => Box::new(vrc24::Vrc24::new(cart)),
        24 | 26 => Box::new(vrc67::Vrc6::new(cart)),
        32 => Box::new(irem::G101::new(cart)),
        33 | 48 => Box::new(taito::Tc0190::new(cart)),
        34 if cart.submapper == 1 || cart.submapper == 0 && cart.chr.len() > 0x2000 => {
            Box::new(small::Nina1::default())
        }
        64 | 158 => Box::new(rambo1::Rambo1::new(cart)),
        65 => Box::new(irem::H3001::default()),
        67 => Box::new(sunsoft::Sunsoft3::default()),
        68 => Box::new(sunsoft::Sunsoft4::default()),
        69 => Box::new(fme7::Fme7::default()),
        71 => Box::new(small::Camerica::default()),
        72 | 92 => Box::new(small::Jaleco::new(cart)),
        73 => Box::new(vrc13::Vrc3::default()),
        75 | 151 => Box::new(vrc13::Vrc1::default()),
        76 | 88 | 95 | 154 | 206 => Box::new(namco108::Namco108::new(cart)),
        80 | 207 => Box::new(taito::X1005::new(cart)),
        82 => Box::new(taito::X1017::default()),
        85 => Box::new(vrc67::Vrc7::default()),
        185 => Box::new(small::Protected::new(cart)),
        226 => Box::new(multicarts::Bmc226::default()),
        232 => Box::new(multicarts::Quattro::default()),
        _ => return latches::board(cart),
    })
}
