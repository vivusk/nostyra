//! What the camera in a remote's front sees: the two lamps of the sensor bar. After WiiBrew,
//! "Wiimote", "IR Camera".

/// The camera's picture.
const WIDTH: f32 = 1024.0;
const HEIGHT: f32 = 768.0;
/// How far from the middle the lamps are when somebody sits in front of a television.
const HALF_BAR: f32 = 100.0;
/// What the camera sees when somebody points at the middle of the television: the bar is above
/// it, as the settings say. Then how much a half of the television moves that. Measured with
/// Super Mario Galaxy and Mario Kart Wii: a finger on the picture is where they show their hand.
const MIDDLE: [f32; 2] = [WIDTH / 2.0, 469.0];
const REACH: [f32; 2] = [-227.0, 230.0];
/// The size of a lamp, of 15.
const SIZE: u8 = 3;

/// The lamps for a place on the television, from -1 to 1, right and down. The remote is held
/// upright: shaking it changes what it feels, not what it sees.
pub fn lamps(pointer: Option<[f32; 2]>) -> [Option<[u16; 2]>; 4] {
    let Some(pointer) = pointer else {
        return [None; 4];
    };
    let [x, y]: [f32; 2] = std::array::from_fn(|i| MIDDLE[i] + pointer[i] * REACH[i]);
    let lamp = |x: f32| {
        let inside = (0.0..WIDTH - 1.0).contains(&x) && (0.0..HEIGHT - 1.0).contains(&y);
        inside.then_some([x as u16, y as u16])
    };
    [lamp(x - HALF_BAR), lamp(x + HALF_BAR), None, None]
}

/// Two lamps in five bytes: a nothing has all bits set.
pub fn basic(lamps: &[Option<[u16; 2]>; 4]) -> [u8; 10] {
    let mut data = [0; 10];
    for (part, pair) in data
        .as_chunks_mut::<5>()
        .0
        .iter_mut()
        .zip(lamps.as_chunks::<2>().0)
    {
        let [a, b] = pair.map(|lamp| lamp.unwrap_or([0x3FF; 2]));
        let high = |[x, y]: [u16; 2]| ((y >> 8 & 3) << 2 | x >> 8 & 3) as u8;
        *part = [
            a[0] as u8,
            a[1] as u8,
            high(a) << 4 | high(b),
            b[0] as u8,
            b[1] as u8,
        ];
    }
    data
}

/// A lamp in three bytes, with its size.
pub fn extended(lamps: &[Option<[u16; 2]>; 4]) -> [u8; 12] {
    let mut data = [0xFF; 12];
    for (part, lamp) in data.as_chunks_mut::<3>().0.iter_mut().zip(lamps) {
        if let Some([x, y]) = lamp {
            let high = ((y >> 8 & 3) << 6 | (x >> 8 & 3) << 4) as u8;
            *part = [*x as u8, *y as u8, high | SIZE];
        }
    }
    data
}

/// A lamp in nine bytes: also its edges, in steps of eight, and how bright it is.
pub fn full(lamps: &[Option<[u16; 2]>; 4]) -> [u8; 36] {
    let mut data = [0xFF; 36];
    let short = extended(lamps);
    for (i, (part, lamp)) in data
        .as_chunks_mut::<9>()
        .0
        .iter_mut()
        .zip(lamps)
        .enumerate()
    {
        if let Some([x, y]) = lamp {
            let (x, y) = ((x / 8) as u8, (y / 8) as u8);
            let (left, top) = (x.saturating_sub(1), y.saturating_sub(1));
            part[..3].copy_from_slice(&short[i * 3..][..3]);
            part[3..].copy_from_slice(&[left, top, x + 1, y + 1, 0, 0x40]);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_are_packed_as_documented() {
        let lamps = [Some([0x0A1, 0x2AA]), Some([0x399, 0x2AE]), None, None];
        // The example of the calibration block, which has the same packing.
        assert_eq!(basic(&lamps)[..5], [0xA1, 0xAA, 0x8B, 0x99, 0xAE]);
        assert_eq!(basic(&lamps)[5..], [0xFF; 5]);
        assert_eq!(extended(&lamps)[..3], [0xA1, 0xAA, 0x80 | SIZE]);
        assert_eq!(full(&lamps)[18..], [0xFF; 18]);
    }

    #[test]
    fn the_whole_television_can_be_reached() {
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                let seen = lamps(Some([x, y]));
                assert!(seen[0].is_some() && seen[1].is_some());
            }
        }
        assert_eq!(lamps(None), [None; 4]);
    }
}
