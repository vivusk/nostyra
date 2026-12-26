//! The filter that hides the borders between blocks (8.7).

use super::macroblock::{Macroblock, Way};
use super::transform::chroma_quantizer;

const ALPHA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 5, 6, 7, 8, 9, 10, 12, 13, 15, 17, 20,
    22, 25, 28, 32, 36, 40, 45, 50, 56, 63, 71, 80, 90, 101, 113, 127, 144, 162, 182, 203, 226,
    255, 255,
];
const BETA: [u8; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 6, 6, 7, 7, 8, 8,
    9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15, 16, 16, 17, 17, 18, 18,
];
/// How far samples may move, for the strengths 1 to 3.
const MOST: [[u8; 52]; 3] = [
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 5, 5, 6, 7, 8, 8, 10, 11, 12, 13, 15, 17,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2,
        2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 23, 25,
    ],
];

/// What the quantizers on both sides allow.
struct Limits {
    alpha: i32,
    beta: i32,
    most: [i32; 3],
}

impl Limits {
    fn new(quantizers: [i32; 2], block: &Macroblock) -> Option<Self> {
        let mean = (quantizers[0] + quantizers[1] + 1) >> 1;
        let index = |offset: i8| (mean + i32::from(offset)).clamp(0, 51) as usize;
        let (a, b) = (index(block.filter.alpha), index(block.filter.beta));
        let limits = Self {
            alpha: ALPHA[a].into(),
            beta: BETA[b].into(),
            most: MOST.map(|most| most[a].into()),
        };
        (limits.alpha != 0 && limits.beta != 0).then_some(limits)
    }
}

/// A row of blocks along a border: `at` is the first sample behind it, `along` leads to the
/// next one, `over` over the border.
#[derive(Clone, Copy)]
struct Border {
    at: usize,
    along: usize,
    over: usize,
}

fn clip(number: i32) -> u8 {
    number.clamp(0, 255) as u8
}

fn filter_luma(plane: &mut [u8], border: Border, strengths: [u8; 4], limits: &Limits) {
    let Border { at, along, over } = border;
    for (part, strength) in strengths.into_iter().enumerate() {
        if strength == 0 {
            continue;
        }
        for i in 0..4 {
            let at = at + (4 * part + i) * along;
            let line = &mut plane[at - 4 * over..=at + 3 * over];
            let one = |i: usize| i32::from(line[i * over]);
            let [p3, p2, p1, p0, q0, q1, q2, q3] = [0, 1, 2, 3, 4, 5, 6, 7].map(one);
            let (step, beta) = ((p0 - q0).abs(), limits.beta);
            if step >= limits.alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
                continue;
            }
            let (is_p_even, is_q_even) = ((p2 - p0).abs() < beta, (q2 - q0).abs() < beta);
            let mut put = |i: usize, sample: i32| line[i * over] = sample as u8;
            if strength == 4 {
                let is_small = step < (limits.alpha >> 2) + 2;
                if is_p_even && is_small {
                    put(3, (p2 + 2 * (p1 + p0 + q0) + q1 + 4) >> 3);
                    put(2, (p2 + p1 + p0 + q0 + 2) >> 2);
                    put(1, (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3);
                } else {
                    put(3, (2 * p1 + p0 + q1 + 2) >> 2);
                }
                if is_q_even && is_small {
                    put(4, (p1 + 2 * (p0 + q0 + q1) + q2 + 4) >> 3);
                    put(5, (p0 + q0 + q1 + q2 + 2) >> 2);
                    put(6, (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3);
                } else {
                    put(4, (2 * q1 + q0 + p1 + 2) >> 2);
                }
                continue;
            }
            let few = limits.most[usize::from(strength) - 1];
            let most = few + i32::from(is_p_even) + i32::from(is_q_even);
            let change = ((4 * (q0 - p0) + p1 - q1 + 4) >> 3).clamp(-most, most);
            let second = |far: i32, near: i32| {
                near + ((far + ((p0 + q0 + 1) >> 1) - 2 * near) >> 1).clamp(-few, few)
            };
            if is_p_even {
                put(2, second(p2, p1));
            }
            if is_q_even {
                put(5, second(q2, q1));
            }
            put(3, clip(p0 + change).into());
            put(4, clip(q0 - change).into());
        }
    }
}

fn filter_chroma(plane: &mut [u8], border: Border, strengths: [u8; 4], limits: &Limits) {
    let Border { at, along, over } = border;
    for (part, strength) in strengths.into_iter().enumerate() {
        if strength == 0 {
            continue;
        }
        for i in 0..2 {
            let at = at + (2 * part + i) * along;
            let line = &mut plane[at - 2 * over..=at + over];
            let [p1, p0, q0, q1] = [0, 1, 2, 3].map(|i| i32::from(line[i * over]));
            let beta = limits.beta;
            if (p0 - q0).abs() >= limits.alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta
            {
                continue;
            }
            let (p, q) = if strength == 4 {
                (
                    ((2 * p1 + p0 + q1 + 2) >> 2) as u8,
                    ((2 * q1 + q0 + p1 + 2) >> 2) as u8,
                )
            } else {
                let most = limits.most[usize::from(strength) - 1] + 1;
                let change = ((4 * (q0 - p0) + p1 - q1 + 4) >> 3).clamp(-most, most);
                (clip(p0 + change), clip(q0 - change))
            };
            (line[over], line[2 * over]) = (p, q);
        }
    }
}

/// Whether two blocks come from different places.
fn is_other_motion(p: (&Macroblock, usize), q: (&Macroblock, usize)) -> bool {
    let of = |(block, at): (&Macroblock, usize), list: usize| {
        let picture = block.pictures[list][at / 8 * 2 + at % 4 / 2];
        (picture, block.motion[list][at])
    };
    let is_far = |(_, p): (i8, [i16; 2]), (_, q): (i8, [i16; 2])| {
        p[0].abs_diff(q[0]) >= 4 || p[1].abs_diff(q[1]) >= 4
    };
    let differ = |p: (i8, [i16; 2]), q: (i8, [i16; 2])| p.0 >= 0 && is_far(p, q);
    let (p, q) = ([of(p, 0), of(p, 1)], [of(q, 0), of(q, 1)]);
    let is_same = p[0].0 == q[0].0 && p[1].0 == q[1].0;
    let is_crossed = p[0].0 == q[1].0 && p[1].0 == q[0].0;
    let straight = || differ(p[0], q[0]) || differ(p[1], q[1]);
    let crossed = || differ(p[0], q[1]) || differ(p[1], q[0]);
    match (is_same, is_crossed) {
        (false, false) => true,
        (true, false) => straight(),
        (false, true) => crossed(),
        (true, true) => straight() && crossed(),
    }
}

fn strengths(
    p: &Macroblock,
    q: &Macroblock,
    is_edge: bool,
    places: impl Fn(usize) -> [usize; 2],
) -> [u8; 4] {
    if p.way.is_intra() || q.way.is_intra() {
        return [if is_edge { 4 } else { 3 }; 4];
    }
    std::array::from_fn(|i| {
        let [at_p, at_q] = places(i);
        if p.coded >> at_p & 1 != 0 || q.coded >> at_q & 1 != 0 {
            2
        } else {
            u8::from(is_other_motion((p, at_p), (q, at_q)))
        }
    })
}

/// Filters a whole picture. Macroblocks that were not decoded stay as they are.
pub fn filter(planes: &mut [Vec<u8>; 3], blocks: &[Macroblock], wide: usize, offset: i32) {
    for (number, q) in blocks.iter().enumerate() {
        if !q.filter.is_on || q.way == Way::Missing {
            continue;
        }
        let (x, y) = (number % wide, number / wide);
        let neighbour = |is_there: bool, distance: usize| {
            let p = is_there.then(|| &blocks[number - distance])?;
            let is_meant = !q.filter.stops_at_slices || p.slice == q.slice;
            (p.way != Way::Missing && is_meant).then_some(p)
        };
        let before = [neighbour(x > 0, 1), neighbour(y > 0, wide)];
        for (direction, before) in before.into_iter().enumerate() {
            let is_down = direction == 1;
            for edge in 0..4 {
                let Some(p) = (if edge == 0 { before } else { Some(q) }) else {
                    continue;
                };
                // Nothing is different inside of a macroblock that is one piece.
                if edge != 0 && !q.way.is_intra() && q.is_even {
                    continue;
                }
                let strengths = strengths(p, q, edge == 0, |i| {
                    let last = (edge + 3) % 4;
                    if is_down {
                        [4 * last + i, 4 * edge + i]
                    } else {
                        [4 * i + last, 4 * i + edge]
                    }
                });
                if strengths == [0; 4] {
                    continue;
                }
                let border = |stride: usize, size: usize| {
                    let at = size * (y * stride + x)
                        + size / 4 * edge * if is_down { stride } else { 1 };
                    let (along, over) = if is_down { (1, stride) } else { (stride, 1) };
                    Border { at, along, over }
                };
                let quantizers = [p.quantizer, q.quantizer].map(i32::from);
                if let Some(limits) = Limits::new(quantizers, q) {
                    filter_luma(&mut planes[0], border(16 * wide, 16), strengths, &limits);
                }
                if edge % 2 != 0 {
                    continue;
                }
                let quantizers = quantizers.map(|it| chroma_quantizer(it, offset));
                if let Some(limits) = Limits::new(quantizers, q) {
                    for plane in &mut planes[1..] {
                        filter_chroma(plane, border(8 * wide, 8), strengths, &limits);
                    }
                }
            }
        }
    }
}
