//! Prediction from other pictures (8.4.2).

use super::headers::Weight;

/// Samples of a macroblock, or of a part of it, in rows of 16.
pub type Samples = [u8; 256];

/// One plane of a picture.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub samples: &'a [u8],
    pub wide: usize,
}

/// A part of a plane. Outside of the picture, it goes on as it is at the border.
struct Window<'a> {
    samples: &'a [u8],
    stride: usize,
}

/// The largest one: a macroblock with two samples before it and three behind it.
type Copied = [u8; 21 * 21];

impl<'a> Window<'a> {
    fn new(plane: Plane<'a>, [x, y]: [i32; 2], size: [usize; 2], copied: &'a mut Copied) -> Self {
        let wide = plane.wide;
        let high = plane.samples.len() / wide;
        let is_inside = |at: i32, size: usize, whole: usize| {
            usize::try_from(at).is_ok_and(|at| at + size <= whole)
        };
        if is_inside(x, size[0], wide) && is_inside(y, size[1], high) {
            return Self {
                samples: &plane.samples[y as usize * wide + x as usize..],
                stride: wide,
            };
        }
        let near = |at: i32, whole: usize| at.clamp(0, whole as i32 - 1) as usize;
        for (row, line) in copied
            .as_chunks_mut::<21>()
            .0
            .iter_mut()
            .take(size[1])
            .enumerate()
        {
            let from = &plane.samples[near(y + row as i32, high) * wide..][..wide];
            for (column, sample) in line[..size[0]].iter_mut().enumerate() {
                *sample = from[near(x + column as i32, wide)];
            }
        }
        Self {
            samples: copied,
            stride: 21,
        }
    }

    #[inline]
    fn line(&self, y: usize) -> &[u8] {
        &self.samples[y * self.stride..]
    }
}

#[inline]
fn clip(number: i32) -> u8 {
    number.clamp(0, 255) as u8
}

/// The filter for samples between others.
#[inline]
fn between([a, b, c, d, e, f]: [i32; 6]) -> i32 {
    a + f - 5 * (b + e) + 20 * (c + d)
}

/// Between two samples of a row. The window begins two samples before the block.
fn across<const N: usize>(from: &Window<'_>, first: usize, high: usize, to: &mut Samples) {
    for (y, to) in to.as_chunks_mut::<16>().0.iter_mut().take(high).enumerate() {
        let line = &from.line(first + y)[..N + 5];
        for (x, to) in to[..N].iter_mut().enumerate() {
            let six = std::array::from_fn(|i| line[x + i].into());
            *to = clip((between(six) + 16) >> 5);
        }
    }
}

/// Between two samples of a column.
fn down<const N: usize>(from: &Window<'_>, first: usize, high: usize, to: &mut Samples) {
    for (y, to) in to.as_chunks_mut::<16>().0.iter_mut().take(high).enumerate() {
        let lines: [&[u8]; 6] = std::array::from_fn(|i| &from.line(y + i)[first..first + N]);
        for (x, to) in to[..N].iter_mut().enumerate() {
            let six = lines.map(|line| line[x].into());
            *to = clip((between(six) + 16) >> 5);
        }
    }
}

/// In the middle of four samples.
fn middle<const N: usize>(from: &Window<'_>, high: usize, to: &mut Samples) {
    let mut sums = [[0_i16; N]; 21];
    for (y, sums) in sums.iter_mut().take(high + 5).enumerate() {
        let line = &from.line(y)[..N + 5];
        for (x, sum) in sums.iter_mut().enumerate() {
            *sum = between(std::array::from_fn(|i| line[x + i].into())) as i16;
        }
    }
    for (y, to) in to.as_chunks_mut::<16>().0.iter_mut().take(high).enumerate() {
        let lines: [&[i16; N]; 6] = std::array::from_fn(|i| &sums[y + i]);
        for (x, to) in to[..N].iter_mut().enumerate() {
            let six = lines.map(|line| line[x].into());
            *to = clip((between(six) + 512) >> 10);
        }
    }
}

fn whole<const N: usize>(from: &Window<'_>, [x, y]: [usize; 2], high: usize, to: &mut Samples) {
    for (row, to) in to.as_chunks_mut::<16>().0.iter_mut().take(high).enumerate() {
        to[..N].copy_from_slice(&from.line(y + row)[x..x + N]);
    }
}

/// The even middle between two predictions.
pub fn mix(to: &mut Samples, other: &Samples) {
    for (to, other) in to.iter_mut().zip(other) {
        *to = ((u16::from(*to) + u16::from(*other) + 1) >> 1) as u8;
    }
}

fn luma_of<const N: usize>(from: &Window<'_>, parts: [usize; 2], high: usize, to: &mut Samples) {
    let mut other = [0; 256];
    match parts {
        [0, 0] => return whole::<N>(from, [2, 2], high, to),
        [2, 0] => return across::<N>(from, 2, high, to),
        [0, 2] => return down::<N>(from, 2, high, to),
        [2, 2] => return middle::<N>(from, high, to),
        [x, 0] => {
            across::<N>(from, 2, high, to);
            whole::<N>(from, [2 + x / 2, 2], high, &mut other);
        }
        [0, y] => {
            down::<N>(from, 2, high, to);
            whole::<N>(from, [2, 2 + y / 2], high, &mut other);
        }
        [2, y] => {
            middle::<N>(from, high, to);
            across::<N>(from, 2 + y / 2, high, &mut other);
        }
        [x, 2] => {
            middle::<N>(from, high, to);
            down::<N>(from, 2 + x / 2, high, &mut other);
        }
        [x, y] => {
            across::<N>(from, 2 + y / 2, high, to);
            down::<N>(from, 2 + x / 2, high, &mut other);
        }
    }
    mix(to, &other);
}

/// Predicts a square of `size` samples at `at`, moved by quarters of a sample.
pub fn luma(from: Plane<'_>, at: [i32; 2], size: usize, motion: [i16; 2], to: &mut Samples) {
    let motion = motion.map(i32::from);
    let parts = motion.map(|motion| (motion & 3) as usize);
    let start = [0, 1].map(|i| at[i] + (motion[i] >> 2) - 2);
    let mut copied = [0; 21 * 21];
    let window = Window::new(from, start, [size + 5; 2], &mut copied);
    match size {
        16 => luma_of::<16>(&window, parts, size, to),
        8 => luma_of::<8>(&window, parts, size, to),
        _ => luma_of::<4>(&window, parts, size, to),
    }
}

fn chroma_of<const N: usize>(from: &Window<'_>, parts: [u32; 2], to: &mut Samples) {
    let [x, y] = parts;
    let factors = [(8 - x) * (8 - y), x * (8 - y), (8 - x) * y, x * y];
    for (row, to) in to.as_chunks_mut::<16>().0.iter_mut().take(N).enumerate() {
        let (line, next) = (&from.line(row)[..=N], &from.line(row + 1)[..=N]);
        for (x, to) in to[..N].iter_mut().enumerate() {
            let four = [line[x], line[x + 1], next[x], next[x + 1]].map(u32::from);
            let sum: u32 = (0..4).map(|i| factors[i] * four[i]).sum();
            *to = ((sum + 32) >> 6) as u8;
        }
    }
}

/// The same in another plane, which has half the size and moves by eighths.
pub fn chroma(from: Plane<'_>, at: [i32; 2], size: usize, motion: [i16; 2], to: &mut Samples) {
    let motion = motion.map(i32::from);
    let parts = motion.map(|motion| (motion & 7) as u32);
    let start = [0, 1].map(|i| at[i] + (motion[i] >> 3));
    let mut copied = [0; 21 * 21];
    let window = Window::new(from, start, [size + 1; 2], &mut copied);
    match size {
        8 => chroma_of::<8>(&window, parts, to),
        4 => chroma_of::<4>(&window, parts, to),
        _ => chroma_of::<2>(&window, parts, to),
    }
}

pub fn weigh(samples: &mut Samples, weight: Weight) {
    let round = (1 << weight.logarithm) >> 1;
    for sample in samples {
        let sum = i32::from(*sample) * weight.weight + round;
        *sample = clip((sum >> weight.logarithm) + weight.offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Straight from the standard, sample by sample (8.4.2.2.1).
    fn slow(plane: Plane<'_>, [x, y]: [i32; 2], motion: [i16; 2]) -> u8 {
        let high = plane.samples.len() / plane.wide;
        let whole = |x: i32, y: i32| {
            let x = x.clamp(0, plane.wide as i32 - 1) as usize;
            let y = y.clamp(0, high as i32 - 1) as usize;
            i32::from(plane.samples[y * plane.wide + x])
        };
        let [mx, my] = motion.map(i32::from);
        let (x, y) = (x + (mx >> 2), y + (my >> 2));
        let six = |sample: &dyn Fn(i32) -> i32| between([-2, -1, 0, 1, 2, 3].map(sample));
        let b1 = |x: i32, y: i32| six(&|i| whole(x + i, y));
        let half = |sum: i32| i32::from(clip((sum + 16) >> 5));
        let b = |y: i32| half(b1(x, y));
        let h = |x: i32| half(six(&|i| whole(x, y + i)));
        let j = i32::from(clip((six(&|i| b1(x, y + i)) + 512) >> 10));
        let g = whole(x, y);
        let mean = |a: i32, b: i32| (a + b + 1) >> 1;
        let sample = match (mx & 3, my & 3) {
            (0, 0) => g,
            (0, 1) => mean(g, h(x)),
            (0, 2) => h(x),
            (0, 3) => mean(whole(x, y + 1), h(x)),
            (1, 0) => mean(g, b(y)),
            (1, 1) => mean(b(y), h(x)),
            (1, 2) => mean(h(x), j),
            (1, 3) => mean(h(x), b(y + 1)),
            (2, 0) => b(y),
            (2, 1) => mean(b(y), j),
            (2, 2) => j,
            (2, 3) => mean(j, b(y + 1)),
            (3, 0) => mean(whole(x + 1, y), b(y)),
            (3, 1) => mean(b(y), h(x + 1)),
            (3, 2) => mean(j, h(x + 1)),
            _ => mean(h(x + 1), b(y + 1)),
        };
        sample as u8
    }

    #[test]
    fn all_places_between_samples_are_as_in_the_standard() {
        let mut random = 1_u32;
        let mut next = move || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            random >> 16
        };
        // Mostly far apart, so that sums go below 0 and over 255.
        let samples: Vec<u8> = (0..48 * 32)
            .map(|_| [0, 255, next() as u8][next() as usize % 3])
            .collect();
        let plane = Plane {
            samples: &samples,
            wide: 48,
        };
        for case in 0..3000 {
            let size = [4, 8, 16][case % 3];
            let at = [next() % 40, next() % 28].map(|at| at as i32);
            let far = if case % 50 == 0 { 0x1_0000 } else { 160 };
            let motion = [(); 2].map(|()| (next() as i32 % far - far / 2) as i16);
            let mut to = [0; 256];
            luma(plane, at, size, motion, &mut to);
            for y in 0..size {
                for x in 0..size {
                    let place = [at[0] + x as i32, at[1] + y as i32];
                    assert_eq!(to[16 * y + x], slow(plane, place, motion), "{motion:?}");
                }
            }
        }
    }
}
