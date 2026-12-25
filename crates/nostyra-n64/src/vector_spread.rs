//! The lanes of `vt` that an instruction of the vector unit works with, by its element field.
//!
//! More than half of all vector instructions ask for this. A constant order of lanes costs the
//! host next to nothing, one that is only known at run time a lot: so there is a function for
//! each kind of order, and the lane to begin with is a number.

use crate::vector::Lanes;

/// Elements 0 and 1.
#[inline(always)]
pub fn eight(v: &Lanes, _: usize) -> Lanes {
    *v
}

/// Elements 2 and 3: the first or the second lane of each pair.
#[inline(always)]
pub fn four(v: &Lanes, element: usize) -> Lanes {
    if element & 1 == 0 {
        [v[0], v[0], v[2], v[2], v[4], v[4], v[6], v[6]]
    } else {
        [v[1], v[1], v[3], v[3], v[5], v[5], v[7], v[7]]
    }
}

/// Elements 4 to 7: one lane of each half.
#[inline(always)]
pub fn two(v: &Lanes, element: usize) -> Lanes {
    let (a, b) = (v[element & 3], v[element & 3 | 4]);
    [a, a, a, a, b, b, b, b]
}

/// Elements 8 to 15: one lane.
#[inline(always)]
pub fn one(v: &Lanes, element: usize) -> Lanes {
    [v[element & 7]; 8]
}

/// Any element.
#[inline(always)]
pub fn spread(v: &Lanes, element: usize) -> Lanes {
    match element {
        0 | 1 => eight(v, element),
        2 | 3 => four(v, element),
        4..=7 => two(v, element),
        _ => one(v, element),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_element_takes_the_right_lanes() {
        let rows = [
            "01234567", "01234567", "00224466", "11335577", "00004444", "11115555", "22226666",
            "33337777", "00000000", "11111111", "22222222", "33333333", "44444444", "55555555",
            "66666666", "77777777",
        ];
        let v = [0, 1, 2, 3, 4, 5, 6, 7];
        for (element, row) in rows.iter().enumerate() {
            let right: Vec<u16> = row.bytes().map(|digit| (digit - b'0').into()).collect();
            assert_eq!(spread(&v, element)[..], right, "element {element}");
        }
    }
}
