//! Tables of the functions that run one kind of instruction each.

/// All functions `$name::<0>` to `$name::<255>`, as an array of `$step`: what a number of eight
/// bits leads to. A processor whose instructions go on to the next one's function looks there.
#[macro_export]
macro_rules! functions_by_number {
    ($step:ty, $name:ident) => {{
        const ROWS: [[$step; 16]; 16] = $crate::functions_by_number!(@rows $name
            0 16 32 48 64 80 96 112 128 144 160 176 192 208 224 240);
        let mut all = [ROWS[0][0]; 256];
        let mut number = 0;
        while number < 256 {
            all[number] = ROWS[number / 16][number % 16];
            number += 1;
        }
        all
    }};
    (@rows $name:ident $($from:literal)*) => {
        [$([
            $name::<{ $from }>,
            $name::<{ $from + 1 }>,
            $name::<{ $from + 2 }>,
            $name::<{ $from + 3 }>,
            $name::<{ $from + 4 }>,
            $name::<{ $from + 5 }>,
            $name::<{ $from + 6 }>,
            $name::<{ $from + 7 }>,
            $name::<{ $from + 8 }>,
            $name::<{ $from + 9 }>,
            $name::<{ $from + 10 }>,
            $name::<{ $from + 11 }>,
            $name::<{ $from + 12 }>,
            $name::<{ $from + 13 }>,
            $name::<{ $from + 14 }>,
            $name::<{ $from + 15 }>,
        ],)*]
    };
}

#[cfg(test)]
mod tests {
    fn own<const NUMBER: u8>() -> u8 {
        NUMBER
    }

    #[test]
    fn each_number_leads_to_its_function() {
        static ALL: [fn() -> u8; 256] = functions_by_number!(fn() -> u8, own);
        for (number, function) in ALL.iter().enumerate() {
            assert_eq!(usize::from(function()), number);
        }
    }
}
