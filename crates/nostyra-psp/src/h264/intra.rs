//! Prediction from the samples around a block in the same picture (8.3).

/// The way that all samples of a block are the same.
pub const EVEN: u8 = 2;

/// Which samples around a block there are: to the left, above.
#[derive(Clone, Copy)]
pub struct Around {
    pub left: bool,
    pub above: bool,
}

/// Where there are none.
const NOTHING: u8 = 128;

/// Predicts a block of 4x4 samples at `at`. `has_right`: there are those above to the right.
pub fn block(
    plane: &mut [u8],
    stride: usize,
    at: usize,
    mode: u8,
    around: Around,
    has_right: bool,
) {
    // From the lowest one to the left over the corner to the last one above.
    let mut edge = [NOTHING; 13];
    if around.left {
        for y in 0..4 {
            edge[3 - y] = plane[at + y * stride - 1];
        }
    }
    if around.above {
        let above = at - stride;
        let count = if has_right { 8 } else { 4 };
        edge[5..5 + count].copy_from_slice(&plane[above..above + count]);
        if !has_right {
            let last = edge[8];
            edge[9..].fill(last);
        }
        if around.left {
            edge[4] = plane[above - 1];
        }
    }
    let one = |i: usize| u32::from(edge[i]);
    let two = |i: usize| ((one(i) + one(i + 1) + 1) >> 1) as u8;
    // Around a middle one.
    let three = |i: usize| ((one(i - 1) + 2 * one(i) + one(i + 1) + 2) >> 2) as u8;
    let mut put = |sample: &dyn Fn(usize, usize) -> u8| {
        for y in 0..4 {
            for x in 0..4 {
                plane[at + y * stride + x] = sample(x, y);
            }
        }
    };
    match mode {
        0 => put(&|x, _| edge[5 + x]),
        1 => put(&|_, y| edge[3 - y]),
        3 => {
            let last = ((one(11) + 3 * one(12) + 2) >> 2) as u8;
            put(&|x, y| if x + y == 6 { last } else { three(6 + x + y) });
        }
        4 => put(&|x, y| three(4 + x - y)),
        5 => put(&|x, y| match y {
            2.. if x == 0 => three(5 - y),
            0 | 2 => two(4 + x - y / 2),
            _ => three(4 + x - y / 2),
        }),
        6 => put(&|x, y| match x {
            2.. if y == 0 => three(3 + x),
            0 | 2 => two(3 + x / 2 - y),
            _ => three(4 + x / 2 - y),
        }),
        7 => put(&|x, y| {
            let i = 5 + x + y / 2;
            if y % 2 == 0 {
                two(i)
            } else {
                three(i + 1)
            }
        }),
        8 => put(&|x, y| match x + 2 * y {
            z @ (0 | 2 | 4) => two(2 - z / 2),
            z @ (1 | 3) => three(2 - z / 2),
            5 => ((one(1) + 3 * one(0) + 2) >> 2) as u8,
            _ => edge[0],
        }),
        _ => {
            let left = || (0..4).map(one).sum::<u32>();
            let above = || (5..9).map(one).sum::<u32>();
            let sample = match (around.left, around.above) {
                (true, true) => (left() + above() + 4) >> 3,
                (true, false) => (left() + 2) >> 2,
                (false, true) => (above() + 2) >> 2,
                (false, false) => NOTHING.into(),
            };
            put(&|_, _| sample as u8);
        }
    }
}

/// Samples of a whole macroblock in one plane: 16 or 8 in each direction.
struct Edges<const N: usize> {
    left: [u8; N],
    above: [u8; N],
    corner: u8,
}

impl<const N: usize> Edges<N> {
    fn new(plane: &[u8], stride: usize, at: usize, around: Around) -> Self {
        let mut edges = Self {
            left: [NOTHING; N],
            above: [NOTHING; N],
            corner: NOTHING,
        };
        if around.left {
            edges.left = std::array::from_fn(|y| plane[at + y * stride - 1]);
        }
        if around.above {
            edges.above.copy_from_slice(&plane[at - stride..][..N]);
            if around.left {
                edges.corner = plane[at - stride - 1];
            }
        }
        edges
    }

    fn fill(
        &self,
        plane: &mut [u8],
        stride: usize,
        at: usize,
        sample: impl Fn(usize, usize) -> u8,
    ) {
        for y in 0..N {
            for (x, to) in plane[at + y * stride..][..N].iter_mut().enumerate() {
                *to = sample(x, y);
            }
        }
    }

    /// An even slope through the edges. `factor` and `shift` belong to the size.
    fn slope(&self, plane: &mut [u8], stride: usize, at: usize, factor: i32, shift: u32) {
        let half = N / 2;
        let slope = |edge: &[u8; N]| {
            let one = |i: usize| i32::from(edge[i]);
            let sum = (0..half).map(|i| {
                let before = if i + 1 == half {
                    self.corner.into()
                } else {
                    one(half - 2 - i)
                };
                (i as i32 + 1) * (one(half + i) - before)
            });
            (factor * sum.sum::<i32>() + (1 << (shift - 1))) >> shift
        };
        let (across, down) = (slope(&self.above), slope(&self.left));
        let middle = 16 * (i32::from(self.left[N - 1]) + i32::from(self.above[N - 1]));
        let from = half as i32 - 1;
        self.fill(plane, stride, at, |x, y| {
            let sum = middle + across * (x as i32 - from) + down * (y as i32 - from);
            ((sum + 16) >> 5).clamp(0, 255) as u8
        });
    }
}

fn sum(samples: &[u8]) -> u32 {
    samples.iter().map(|&sample| u32::from(sample)).sum()
}

/// Predicts the 16x16 samples of a macroblock.
pub fn luma(plane: &mut [u8], stride: usize, at: usize, mode: u8, around: Around) {
    let edges = Edges::<16>::new(plane, stride, at, around);
    match mode {
        0 => edges.fill(plane, stride, at, |x, _| edges.above[x]),
        1 => edges.fill(plane, stride, at, |_, y| edges.left[y]),
        3 => edges.slope(plane, stride, at, 5, 6),
        _ => {
            let (left, above) = (sum(&edges.left), sum(&edges.above));
            let sample = match (around.left, around.above) {
                (true, true) => (left + above + 16) >> 5,
                (true, false) => (left + 8) >> 4,
                (false, true) => (above + 8) >> 4,
                (false, false) => NOTHING.into(),
            };
            edges.fill(plane, stride, at, |_, _| sample as u8);
        }
    }
}

/// Predicts the 8x8 samples of a macroblock in one of the other planes.
pub fn chroma(plane: &mut [u8], stride: usize, at: usize, mode: u8, around: Around) {
    let edges = Edges::<8>::new(plane, stride, at, around);
    match mode {
        1 => edges.fill(plane, stride, at, |_, y| edges.left[y]),
        2 => edges.fill(plane, stride, at, |x, _| edges.above[x]),
        3 => edges.slope(plane, stride, at, 17, 5),
        _ => {
            // Each quarter alone, and those outside of the diagonal from one side if they can.
            let sample: [[u8; 2]; 2] = std::array::from_fn(|y| {
                std::array::from_fn(|x| {
                    let left = || sum(&edges.left[4 * y..4 * y + 4]);
                    let above = || sum(&edges.above[4 * x..4 * x + 4]);
                    let (mut has_left, mut has_above) = (around.left, around.above);
                    if x != y && has_left && has_above {
                        (has_left, has_above) = (y > x, x > y);
                    }
                    let sample = match (has_left, has_above) {
                        (true, true) => (left() + above() + 4) >> 3,
                        (true, false) => (left() + 2) >> 2,
                        (false, true) => (above() + 2) >> 2,
                        (false, false) => NOTHING.into(),
                    };
                    sample as u8
                })
            });
            edges.fill(plane, stride, at, |x, y| sample[y / 4][x / 4]);
        }
    }
}
