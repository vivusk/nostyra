//! `Core::execute` with a function for each kind of instruction: the first byte of its word
//! says what it does, the second one what goes on beside a calculation. The compiler makes
//! them of the same code, and leaves out what the other kinds need. Pages have translated
//! programs instead.

use super::bus::Bus;
use super::core::Core;

type Control = fn(&mut Core, &mut Bus, u16) -> i64;
type Calculation = fn(&mut Core, u16);
type Beside = fn(&mut Core, &mut Bus, u16);

/// From here on instructions calculate, and do something beside it.
const CALCULATIONS: u16 = 0x3000;

/// Sixteen functions for the numbers from `$from` on.
macro_rules! sixteen {
    ($name:ident, $from:expr) => {
        [
            $name::<{ $from }>,
            $name::<{ $from + 1 }>,
            $name::<{ $from + 2 }>,
            $name::<{ $from + 3 }>,
            $name::<{ $from + 4 }>,
            $name::<{ $from + 5 }>,
            $name::<{ $from + 6 }>,
            $name::<{ $from + 7 }>,
            $name::<{ $from + 8 }>,
            $name::<{ $from + 9 }>,
            $name::<{ $from + 10 }>,
            $name::<{ $from + 11 }>,
            $name::<{ $from + 12 }>,
            $name::<{ $from + 13 }>,
            $name::<{ $from + 14 }>,
            $name::<{ $from + 15 }>,
        ]
    };
}

/// Functions by the first half of a byte, then by the second.
macro_rules! table {
    ($name:ident; $($row:literal)*) => { [$(sixteen!($name, $row * 16)),*] };
}

static CONTROLS: [[Control; 16]; 3] = table!(control; 0 1 2);
static ALL_CALCULATIONS: [[Calculation; 16]; 16] =
    table!(calculation; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
static ALL_BESIDE: [[Beside; 16]; 16] = table!(beside; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);

fn control<const FIRST: u16>(core: &mut Core, bus: &mut Bus, code: u16) -> i64 {
    core.control_or_move(bus, FIRST << 8 | code & 0xFF)
}

fn calculation<const FIRST: u16>(core: &mut Core, code: u16) {
    let code = FIRST << 8 | code & 0xFF;
    if FIRST >> 4 == 3 {
        core.logic(code);
    } else {
        core.calculate(code);
    }
}

fn beside<const SECOND: u16>(core: &mut Core, bus: &mut Bus, code: u16) {
    let loaded = core.beside(bus, SECOND);
    let [high, low] = [code >> 12, code >> 8 & 15].map(usize::from);
    ALL_CALCULATIONS[high & 15][low](core, code);
    core.finish(loaded);
}

impl Core {
    /// Does an instruction whose first word is fetched. Gives the cycles beyond the first.
    #[inline(always)]
    pub fn execute_known(&mut self, bus: &mut Bus, code: u16) -> i64 {
        let halves = |byte: u16| (usize::from(byte >> 4 & 15), usize::from(byte & 15));
        if code < CALCULATIONS {
            let (high, low) = halves(code >> 8);
            return CONTROLS
                .get(high)
                .map_or(0, |row| row[low](self, bus, code));
        }
        // The logical ones have a bit less for what goes on beside them.
        let mask = if code < 0x4000 { 0x7F } else { 0xFF };
        let (high, low) = halves(code & mask);
        ALL_BESIDE[high][low](self, bus, code);
        0
    }
}
