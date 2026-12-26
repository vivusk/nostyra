//! Time. The clock counts in a unit that all of the console's clocks are made of.

/// Of the clock.
pub const SECOND: u64 = 1_332_000_000;
pub const MICROSECOND: u64 = SECOND / 1_000_000;
/// Dots of a line with its gap, at 9 MHz.
pub const LINE: u64 = 525 * SECOND / 9_000_000;
pub const LINES: u64 = 286;
/// The first line of the gap between two pictures.
pub const GAP: u64 = 272;
pub const PICTURE: u64 = LINE * LINES;
/// Never.
pub const NEVER: u64 = u64::MAX;

/// Of a half cycle at so many megahertz.
pub const fn half_cycle(megahertz: u32) -> u64 {
    let megahertz = if megahertz == 0 { 1 } else { megahertz };
    let ticks = (666 + megahertz as u64 / 2) / megahertz as u64;
    if ticks == 0 {
        1
    } else {
        ticks
    }
}

pub const fn samples(count: u64) -> u64 {
    count * (SECOND / 100) / 441
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_are_what_programs_ask_for() {
        assert_eq!([222, 333, 266, 111].map(half_cycle), [3, 2, 3, 6]);
        assert_eq!(PICTURE, 22_222_200);
        assert_eq!(samples(44_100), SECOND);
    }
}
