//! What the processor does, next to the same without vector instructions.

use super::{machine, mix, plain, Halves, Words, LANES};

/// Numbers that look random, with many that are easy to get wrong.
struct Source(u64);

impl Source {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (self.0 >> 32) as u32
    }

    fn real(&mut self) -> f32 {
        const SPECIAL: [f32; 16] = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            255.99,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE / 2.0,
            f32::MAX,
            2_147_483_500.0,
            2_147_483_648.0,
            -2_147_483_648.0,
            -2_147_483_900.0,
            16_777_217.0,
        ];
        let number = self.next();
        match number % 4 {
            0 => SPECIAL[number as usize / 4 % SPECIAL.len()],
            1 => f32::from_bits(self.next()),
            _ => (number as i32 / 1000) as f32 / 1024.0,
        }
    }

    fn word(&mut self) -> i32 {
        let number = self.next();
        match number % 4 {
            0 => [0, 1, -1, i32::MAX, i32::MIN, 255, 256, 65535][number as usize / 4 % 8],
            _ => self.next() as i32 >> (number >> 27),
        }
    }

    fn four<T>(&mut self, mut next: impl FnMut(&mut Self) -> T) -> [T; 4] {
        std::array::from_fn(|_| next(self))
    }

    fn halves(&mut self, most: u32) -> [u16; LANES] {
        std::array::from_fn(|_| (self.next() % (most + 1)) as u16)
    }
}

/// Which bits what is no number has differs between processors, and nothing asks for them.
fn same(numbers: [f32; 4]) -> [u32; 4] {
    numbers.map(|number| {
        if number.is_nan() {
            f32::NAN.to_bits()
        } else {
            number.to_bits()
        }
    })
}

const ROUNDS: u32 = 20_000;

#[test]
fn reals_are_as_without_vectors() {
    let mut source = Source(1);
    for _ in 0..ROUNDS {
        let (a, b) = (source.four(Source::real), source.four(Source::real));
        let mask = source.four(|source| -((source.next() & 1) as i32));
        let (x, y) = (machine::reals(a), machine::reals(b));
        macro_rules! check {
            ($to:ident: $($function:ident($($mine:expr),*) = ($($plain:expr),*);)*) => {$(
                let (is, should) = (machine::$function($($mine),*), plain::$function($($plain),*));
                assert_eq!(check!($to, machine, is), check!($to, plain, should),
                    "{} of {a:?} and {b:?}", stringify!($function));
            )*};
            (reals, $of:ident, $value:expr) => { same($of::real_array($value)) };
            (words, $of:ident, $value:expr) => { $of::word_array($value) };
        }
        check!(reals:
            add_reals(x, y) = (a, b);
            times_reals(x, y) = (a, b);
            one_over(x) = (a);
            pick_reals(machine::words(mask), x, y) = (mask, a, b);
            all_reals(a[0]) = (a[0]);
        );
        check!(words:
            whole(x) = (a);
            reaches(x, y) = (a, b);
            exceeds(x, y) = (a, b);
            real_equals(x, y) = (a, b);
        );
    }
}

#[test]
fn words_are_as_without_vectors() {
    let mut source = Source(2);
    for _ in 0..ROUNDS {
        let (a, b) = (source.four(Source::word), source.four(Source::word));
        let mask = source.four(|source| -((source.next() & 1) as i32));
        let (x, y) = (machine::words(a), machine::words(b));
        let small = |words: [i32; 4]| words.map(|word| word & 0x7FFF);
        let (c, d) = (small(a), small(b));
        let (z, w) = (machine::words(c), machine::words(d));
        let by = source.next() % 32;
        macro_rules! check {
            ($($function:ident($($mine:expr),*) = ($($plain:expr),*);)*) => {$(
                assert_eq!(machine::word_array(machine::$function($($mine),*)),
                    plain::$function($($plain),*), "{} of {a:?} and {b:?}", stringify!($function));
            )*};
        }
        check! {
            add(x, y) = (a, b);
            subtract(x, y) = (a, b);
            and(x, y) = (a, b);
            or(x, y) = (a, b);
            xor(x, y) = (a, b);
            shift_down(x, by) = (a, by);
            times_small(z, w) = (c, d);
            least(x, y) = (a, b);
            most(x, y) = (a, b);
            equals(x, y) = (a, b);
            pick(machine::words(mask), x, y) = (mask, a, b);
            all_words(a[0]) = (a[0]);
        }
        let pair = |a: i32, b: i32| u64::from(a as u32) | u64::from(b as u32) << 32;
        let pairs = machine::pairs(pair(a[0], a[1]), pair(a[2], a[3]));
        assert_eq!(machine::word_array(pairs), a);
        let (even, odd) = machine::unweave(x, y);
        let both = (machine::word_array(even), machine::word_array(odd));
        assert_eq!(both, plain::unweave(a, b));
        for (is, should) in [
            (machine::narrow(z, w), plain::narrow(c, d)),
            (
                machine::narrow(machine::words(mask), w),
                plain::narrow(mask, d),
            ),
            (machine::as_halves(x), plain::as_halves(a)),
            (machine::twice(z), plain::twice(c)),
        ] {
            assert_eq!(machine::half_array(is), should);
        }
    }
}

#[test]
fn halves_are_as_without_vectors() {
    let mut source = Source(3);
    for _ in 0..ROUNDS {
        let (a, b) = (source.halves(0xFFFF), source.halves(0xFFFF));
        // For what works only with smaller numbers.
        let (c, d) = (source.halves(0x7FFF), source.halves(0x7FFF));
        let bits = source.next() & 0xFF;
        let mask: [u16; LANES] =
            std::array::from_fn(|lane| ((bits >> lane) as u16 & 1).wrapping_neg());
        let by = source.next() % 16;
        let [x, y, z, w] = [a, b, c, d].map(machine::halves);
        macro_rules! check {
            ($($function:ident($($mine:expr),*) = ($($plain:expr),*);)*) => {$(
                assert_eq!(machine::half_array(machine::$function($($mine),*)),
                    plain::$function($($plain),*), "{} of {a:?} and {b:?}", stringify!($function));
            )*};
        }
        check! {
            add_halves(x, y) = (a, b);
            subtract_halves(x, y) = (a, b);
            times_halves(x, y) = (a, b);
            upper_bytes(x) = (a);
            shift_halves_up(x, by) = (a, by);
            shift_halves_down(x, by) = (a, by);
            and_halves(x, y) = (a, b);
            equal_halves(x, x) = (a, a);
            equal_halves(x, y) = (a, b);
            least_halves(z, w) = (c, d);
            most_halves(z, w) = (c, d);
            pick_halves(machine::halves(mask), x, y) = (mask, a, b);
            all_halves(a[0]) = (a[0]);
        }
        let (even, odd) = machine::unweave_halves(z, w);
        let both = (machine::half_array(even), machine::half_array(odd));
        assert_eq!(both, plain::unweave_halves(c, d));
        let (first, second) = machine::widen(x);
        let both = (machine::word_array(first), machine::word_array(second));
        assert_eq!(both, plain::widen(a));
        assert_eq!(machine::lanes(machine::halves(mask)), bits);
        assert_eq!(Halves::from_lanes(bits).array(), mask);
        assert_eq!(
            Halves::new(a).bytes().as_chunks().0,
            a.map(u16::to_le_bytes)
        );
    }
}

/// Every weight, with the brightest and darkest texels.
#[test]
fn four_texels_mix_by_their_weights() {
    let corners = [0xFF00_80FF, 0x00FF_FFFF, 0x1234_5678, 0xFFFF_FFFF_u32];
    for x in 0..256 {
        for y in 0..256 {
            let both = (x * y) >> 8;
            let weights = [256 + both - x - y, x - both, y - both, both];
            let should = [24, 16, 8, 0].map(|at| {
                let parts = corners.iter().zip(weights);
                let sum: u32 = parts
                    .map(|(texel, weight)| (texel >> at & 0xFF) * weight)
                    .sum();
                (sum >> 8) as u16
            });
            // Only one lane is at this place.
            let lane = (x + y) as usize % LANES;
            let part =
                |part: u32| Words::new(std::array::from_fn(|i| if i == lane { part } else { 77 }));
            let corners = corners.map(|texel| Words::new([texel; LANES]));
            let is = mix(corners, [part(x), part(y)]);
            assert_eq!(is.map(|channel| channel.array()[lane]), should, "{x} {y}");
        }
    }
}
