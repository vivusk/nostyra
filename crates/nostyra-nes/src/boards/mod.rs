//! Cartridge boards ("mappers"): registers that decide which banks the CPU and the PPU see.

use nostyra_core_kit::StateCodec;

use crate::banks::Banks;
use crate::cartridge::Cartridge;
use crate::ppu::Ppu;

mod latches;
mod mmc1;
mod mmc3;

/// What makes a board's interrupt come closer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    None,
    /// CPU cycles.
    Cycles,
    /// Rises of the PPU's address line 12.
    Rises,
}

/// The board of the game in the console.
pub trait Board: Send {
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

    /// The whole state. `banks` is asked again after loading.
    fn sync(&mut self, codec: &mut StateCodec<'_>);

    /// How the board counts. Fixed for a game.
    fn timer(&self) -> Timer {
        Timer::None
    }

    /// Time passes: cycles or rises.
    fn count(&mut self, _steps: u32) {}

    /// How many steps from now the interrupt line goes down, if nothing is written.
    fn steps_to_irq(&self) -> Option<u32> {
        None
    }

    fn irq(&self) -> bool {
        false
    }

    /// Whether the board has to be asked with `ppu_access` first.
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

/// `None` for boards this core does not know: better no game than a broken one.
pub fn board(cart: &Cartridge<'_>) -> Option<Box<dyn Board>> {
    Some(match cart.mapper {
        1 | 155 => Box::new(mmc1::Mmc1::new(cart)),
        4 => Box::new(mmc3::Mmc3::new(cart)),
        _ => return latches::board(cart),
    })
}
