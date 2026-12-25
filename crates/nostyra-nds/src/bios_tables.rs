//! Tables that the ARM7's BIOS gives to sound drivers, worked out by the compiler from what
//! they mean: so they are the same everywhere.

/// The sine of 0 to 88.6 degrees, times 0x7FFF.
pub static SINES: [u16; 64] = make_sines();
/// 768 steps to the next octave: how much more than 0x10000 each is.
pub static PITCHES: [u16; 768] = make_pitches();
/// Volumes from -72.3 dB to 0 in steps of 0.1 dB, 127 for the loudest. The quiet ones are
/// for channels that divide by 2, 4 or 16 (from -6, -12 and -24 dB down).
pub static VOLUMES: [u8; 724] = make_volumes();

/// Where a channel begins to divide by 2, 4 and 16, in steps below the loudest.
const DIVIDERS: [(usize, f64); 3] = [(240, 16.0), (120, 4.0), (60, 2.0)];

const fn make_sines() -> [u16; 64] {
    let mut table = [0; 64];
    let mut i = 0;
    while i < table.len() {
        let x = i as f64 * (std::f64::consts::FRAC_PI_2 / 64.0);
        // The Taylor series.
        let (mut term, mut sum, mut n) = (x, x, 1);
        while n < 12 {
            term = -term * x * x / ((2 * n) * (2 * n + 1)) as f64;
            sum += term;
            n += 1;
        }
        table[i] = (sum * 32767.0) as u16;
        i += 1;
    }
    table
}

/// `base` to the power of `1 / n`, by Newton's method.
const fn root(base: f64, n: u32) -> f64 {
    let (mut guess, mut round) = (1.0 + (base - 1.0) / n as f64, 0);
    while round < 60 {
        let (mut power, mut i) = (1.0, 1);
        while i < n {
            power *= guess;
            i += 1;
        }
        guess += (base / power - guess) / n as f64;
        round += 1;
    }
    guess
}

const fn make_pitches() -> [u16; 768] {
    let mut table = [0; 768];
    let step = root(2.0, 768);
    let (mut pitch, mut i) = (1.0, 0);
    while i < table.len() {
        table[i] = ((pitch - 1.0) * 65536.0 + 0.5) as u16;
        pitch *= step;
        i += 1;
    }
    table
}

const fn make_volumes() -> [u8; 724] {
    let mut table = [0; 724];
    // A tenth of a decibel.
    let step = root(10.0, 200);
    let (mut volume, mut below) = (127.0, 0);
    while below < table.len() {
        let (mut divider, mut i) = (1.0, DIVIDERS.len());
        while i > 0 {
            i -= 1;
            if below > DIVIDERS[i].0 {
                divider = DIVIDERS[i].1;
            }
        }
        table[table.len() - 1 - below] = (volume * divider + 0.5) as u8;
        volume /= step;
        below += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_the_tables_are_right() {
        assert_eq!((SINES[0], SINES[63]), (0, 0x7FF5));
        assert_eq!(
            (PITCHES[0], PITCHES[384], PITCHES[767]),
            (0, 0x6A0A, 0xFF8A)
        );
        assert_eq!((VOLUMES[0], VOLUMES[723]), (0, 127));
        assert!(VOLUMES.iter().all(|&volume| volume <= 127));
    }
}
