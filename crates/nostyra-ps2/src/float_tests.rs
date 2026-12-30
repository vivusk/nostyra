use super::*;

fn bits(value: f32) -> u32 {
    value.to_bits()
}

/// The sum of two operands by integers alone, cut off: slow, and plainly right.
fn exact_sum(a: u32, b: u32) -> u32 {
    let (a, b) = (operand(a), operand(b));
    let parts = |x: u32| {
        let exponent = x >> 23 & 0xFF;
        let fraction = if exponent == 0 {
            0
        } else {
            i128::from(x & 0x7F_FFFF | 0x80_0000)
        };
        (if x >> 31 != 0 { -fraction } else { fraction }, exponent)
    };
    let ((fa, ea), (fb, eb)) = (parts(a), parts(b));
    if fa == 0 && fb == 0 {
        return a & b & SIGN;
    }
    let low = ea.min(eb);
    let (high_part, high, low_part) = if ea >= eb { (fa, ea, fb) } else { (fb, eb, fa) };
    // Beyond this distance the smaller one only shows as "a little less" or "more".
    let distance = (high - low).min(60);
    let low_part = if high - low > 60 {
        low_part.signum()
    } else {
        low_part
    };
    let sum = (high_part << distance) + low_part;
    if sum == 0 {
        return 0;
    }
    let sign = if sum < 0 { SIGN } else { 0 };
    let size = sum.unsigned_abs();
    let top = 127 - size.leading_zeros() as i32;
    let exponent = high as i32 - distance as i32 + top - 23;
    if exponent <= 0 {
        return sign;
    }
    if exponent >= 255 {
        return sign | LARGEST;
    }
    let fraction = if top >= 23 {
        size >> (top - 23)
    } else {
        size << (23 - top)
    };
    sign | (exponent as u32) << 23 | fraction as u32 & 0x7F_FFFF
}

pub fn numbers() -> impl Iterator<Item = (u32, u32)> {
    let mut state = 0x1234_5678_9ABC_DEF1u64;
    (0..400_000).map(move |i| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let (a, mut b) = ((state >> 32) as u32, state as u32);
        // Half of them of a similar size, some with few bits.
        if i % 2 == 0 {
            b = b & 0x80FF_FFFF | a & 0x7F00_0000;
        }
        if i % 5 == 0 {
            b &= 0xFFF0_0000;
        }
        (a, b)
    })
}

#[test]
fn sums_are_cut_off() {
    for (a, b) in numbers() {
        assert_eq!(add(a, b), exact_sum(a, b), "{a:08X} + {b:08X}");
    }
    let tiny = bits(1e-20);
    assert_eq!(subtract(bits(1.0), tiny), 0x3F7F_FFFF);
    assert_eq!(add(bits(1.0), tiny), bits(1.0));
    assert_eq!(subtract(bits(-1.0), tiny), bits(-1.0));
}

#[test]
fn products_quotients_and_roots_are_cut_off() {
    for (a, b) in numbers() {
        let (x, y) = (operand(a), operand(b));
        let product = f32::from_bits(multiply(a, b));
        let exact = f64::from(f32::from_bits(x)) * f64::from(f32::from_bits(y));
        assert!(f64::from(product).abs() <= exact.abs());
        let next = f64::from(f32::from_bits(product.to_bits() + 1));
        assert!(next.abs() > exact.abs() || product.to_bits() & !SIGN == LARGEST || product == 0.0);
        let root = f64::from(f32::from_bits(root(a)));
        assert!(root * root <= f64::from(f32::from_bits(x)).abs());
    }
    assert_eq!(divide(bits(1.0), bits(3.0)), 0x3EAA_AAAA);
    assert_eq!(divide(bits(2.0), bits(3.0)), 0x3F2A_AAAA);
}

#[test]
fn there_is_no_infinity_and_nothing_tiny() {
    let largest = f32::from_bits(LARGEST);
    assert_eq!(multiply(bits(largest), bits(2.0)), LARGEST);
    assert_eq!(multiply(bits(-largest), bits(2.0)), LARGEST | SIGN);
    assert_eq!(multiply(0x7FC0_0000, bits(1.0)), LARGEST);
    assert_eq!(add(0xFF80_0000, 0), LARGEST | SIGN);
    assert_eq!(multiply(bits(1e-30), bits(-1e-30)), SIGN);
    assert_eq!(add(1, 2), 0);
    assert_eq!(larger(0x7FFF_FFFF, bits(1.0)), 0x7FFF_FFFF);
    assert_eq!(larger(SIGN, 0), 0);
    assert_eq!(smaller(bits(-2.0), bits(-1.0)), bits(-2.0));
}

#[test]
fn integers_and_back() {
    assert_eq!(to_integer(bits(1.99), 0), 1);
    assert_eq!(to_integer(bits(-1.99), 0), u32::MAX);
    assert_eq!(to_integer(bits(1.5), 4), 24);
    assert_eq!(to_integer(bits(1e20), 0), i32::MAX as u32);
    assert_eq!(to_integer(bits(-1e20), 12), i32::MIN as u32);
    assert_eq!(from_integer(24, 4), bits(1.5));
    assert_eq!(from_integer(0x7FFF_FFFF, 0), 0x4EFF_FFFF);
}

#[test]
fn integers_and_back_four_at_once() {
    let numbers: Vec<u32> = numbers().map(|(a, b)| a >> (b & 31)).collect();
    for part in numbers.as_chunks::<4>().0 {
        for part in [*part, part.map(|bits| bits.wrapping_neg())] {
            for shift in [0, 4, 12, 15] {
                let to = part.map(|bits| to_integer(bits, shift));
                assert_eq!(four::to_integers(&part, shift), to, "{part:08X?}");
                let from = part.map(|value| from_integer(value, shift));
                assert_eq!(four::from_integers(&part, shift), from, "{part:08X?}");
            }
        }
    }
}

#[test]
fn four_are_outside_of_a_limit_as_their_keys_say() {
    let mut numbers: Vec<u32> = numbers().flat_map(|(a, b)| [a, b]).collect();
    numbers.extend([
        0,
        SIGN,
        1,
        SIGN | 1,
        0x7F80_0000,
        0xFF80_0000,
        0x7FFF_FFFF,
        0,
    ]);
    for (part, limit) in numbers.as_chunks::<4>().0.iter().zip(numbers.iter().rev()) {
        let limit = limit & !SIGN;
        let (above, below) = four::outside(part, limit);
        for i in 0..4 {
            let key = order_of_value(part[i]);
            let (high, low) = (order_of_value(limit), order_of_value(limit | SIGN));
            assert_eq!(above[i] != 0, key > high, "{:08X} {limit:08X}", part[i]);
            assert_eq!(below[i] != 0, key < low, "{:08X} {limit:08X}", part[i]);
        }
    }
}

#[test]
fn four_at_once_are_the_same() {
    type Both = (
        fn(&four::Four, &four::Four) -> four::Four,
        fn(u32, u32) -> u32,
    );
    let all: [Both; 5] = [
        (four::add, add),
        (four::subtract, subtract),
        (four::multiply, multiply),
        (four::larger, larger),
        (four::smaller, smaller),
    ];
    let numbers: Vec<(u32, u32)> = numbers().collect();
    for part in numbers.as_chunks::<4>().0 {
        let (a, b) = (part.map(|pair| pair.0), part.map(|pair| pair.1));
        for (i, (four, one)) in all.iter().enumerate() {
            let single = std::array::from_fn(|i| one(a[i], b[i]));
            assert_eq!(four(&a, &b), single, "{i}: {a:08X?} {b:08X?}");
        }
    }
}
