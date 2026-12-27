//! Pictures that a program writes into memory itself and shows without the graphics chip:
//! error screens, simple homebrew. All others are shown when they are copied out of the
//! frame buffer, see `Work::Copy`.

use crate::console::Console;

const VI: u32 = 0x2000;
/// Bytes that a program sets lengths of lines in, and the points in them.
const STEP: usize = 32;
const POINTS: usize = STEP / 2;

/// Two points that share their colour: Y0 U Y1 V, as in BT.601.
fn colours(four: [u8; 4]) -> [u32; 2] {
    let [first, u, second, v] = four.map(i32::from);
    let (u, v) = (u - 128, v - 128);
    [first, second].map(|y| {
        let y = 298 * (y - 16) + 128;
        let part = |more: i32| ((y + more) >> 8).clamp(0, 255) as u32;
        part(409 * v) << 16 | part(-100 * u - 208 * v) << 8 | part(516 * u)
    })
}

impl Console {
    /// Where the television's lines begin: those of the first field, and of the second.
    fn line_places(&self) -> [u32; 2] {
        let first = self.hw.get32(VI + 0x1C);
        [first, self.hw.get32(VI + 0x24)].map(|place| {
            // One bit for both says what the addresses count.
            let shift = if first >> 28 & 1 != 0 { 5 } else { 0 };
            (place & 0xFF_FFFF) << shift
        })
    }

    /// The picture on the television, if no copy of the frame buffer went to its place.
    pub fn picture_in_memory(&self) -> Option<(Vec<u32>, [usize; 2])> {
        let places = self.line_places();
        let control = self.hw.get(VI + 2);
        let lines = usize::from(self.hw.get(VI) >> 4);
        let picture = usize::from(self.hw.get(VI + 0x48));
        let (stride, width) = ((picture & 0xFF) * STEP, (picture >> 8 & 0x7F) * POINTS);
        let is_on = control & 1 != 0 && lines != 0 && width != 0 && places[0] != 0;
        if !is_on || self.gx.recorder.went_to_television(places[0]) {
            return None;
        }
        let fields = if control & 4 == 0 { 2 } else { 1 };
        let [width, height] = [width.min(720), (lines * fields).min(576)];
        let mut pixels = Vec::with_capacity(width * height);
        for line in 0..height {
            let at = places[line % fields] as usize + line / fields * stride;
            let line = self.ram.get(at..at + width * 2)?;
            pixels.extend(line.as_chunks().0.iter().flat_map(|&four| colours(four)));
        }
        Some((pixels, [width, height]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_of_the_television() {
        assert_eq!(colours([16, 128, 235, 128]), [0, 0xFF_FFFF]);
        let [red, _] = colours([0x51, 0x5A, 0x51, 0xF0]);
        assert!(red >> 16 > 250 && red & 0xFFFF < 0x0202, "{red:06X}");
    }

    #[test]
    fn lines_of_both_fields_take_turns() {
        let mut console = Console::new();
        assert!(console.picture_in_memory().is_none());
        for (at, value) in [(0, 2 << 4), (2, 1), (0x48, 1 << 8 | 2)] {
            console.hw.set(VI + at, value);
        }
        console.hw.set32(VI + 0x1C, 1 << 28 | 0x1000 >> 5);
        console.hw.set32(VI + 0x24, 0x1020 >> 5);
        console.ram[0x1000..0x1080].fill(128);
        console.ram[0x1020..0x1040].fill(16);
        let (pixels, size) = console.picture_in_memory().expect("a picture");
        assert_eq!(size, [16, 4]);
        assert_eq!(pixels[0], pixels[2 * 16]);
        assert_ne!(pixels[0], pixels[16]);
        console.gx.recorder.television[0] = [0x1000, 0x1080];
        assert!(console.picture_in_memory().is_none());
    }
}
