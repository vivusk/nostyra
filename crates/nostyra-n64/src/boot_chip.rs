//! The chip that guards a cartridge. The console asks it for a number at the start, and the
//! games with a 6105 ask it questions while they run.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BootChip {
    Cic6103,
    Cic6105,
    Cic6106,
    /// The 6101 and 6102 work alike.
    Other,
}

/// What the 6105 adds to the next piece of a question, by its last answer. It has two such
/// tables. Worked out from questions that Mupen64Plus-Next was asked by a ROM of our own.
const NEXT: [[u8; 16]; 2] = [
    [4, 7, 10, 7, 14, 5, 14, 1, 12, 15, 8, 15, 6, 3, 6, 9],
    [4, 1, 10, 7, 14, 5, 14, 1, 12, 9, 8, 5, 6, 3, 12, 9],
];
/// Which one comes next: a bit per answer.
const TABLE: [u16; 2] = [0b0100_1001_0110_1101, 0b0000_0011_0110_1111];

impl BootChip {
    /// The number that the loader expects from the chip.
    pub fn seed(self) -> u32 {
        match self {
            Self::Cic6103 => 0x78,
            Self::Cic6105 => 0x91,
            Self::Cic6106 => 0x85,
            Self::Other => 0x3F,
        }
    }

    /// Puts the answer to a question in its place.
    pub fn answer(self, question: &mut [u8]) {
        if self != Self::Cic6105 {
            question.iter_mut().for_each(|byte| *byte = !*byte);
            return;
        }
        let (mut add, mut table) = (11, 0);
        let mut next = |half: u8| {
            let answer = (add + 5 * half) & 15;
            add = NEXT[table][usize::from(answer)];
            table = usize::from(TABLE[table] >> answer & 1);
            answer
        };
        for byte in question {
            let high = next(*byte >> 4);
            *byte = high << 4 | next(*byte & 15);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_6105_answers_like_the_one_that_was_asked() {
        let measured: [[u128; 2]; 5] = [
            [0, 0x00bf_9f9f_9f9f_9f9f_9f9f_9f9f_9f9f_9f9f],
            [u128::MAX >> 8, 0x0069_49a3_250f_49a3_250f_49a3_250f_49a3],
            [
                0x0000_0102_0304_0506_0708_090a_0b0c_0d0e,
                0x00bf_94e0_4d3b_5ec4_e991_1ec8_cd33_72ae,
            ],
            [
                0x0044_2082_3cfd_e6f1_c26b_30f9_0ec7_dd01,
                0x00fd_d3f3_6a38_2876_a283_6e7e_64ab_055a,
            ],
            [
                0x00fd_77b0_7670_eb94_0bd5_335f_973d_aad8,
                0x006f_c96e_f74e_cd08_cd47_030f_6105_7384,
            ],
        ];
        for [question, answer] in measured {
            let mut bytes = question.to_be_bytes();
            BootChip::Cic6105.answer(&mut bytes[1..]);
            assert_eq!(u128::from_be_bytes(bytes), answer, "{question:x}");
        }
    }
}
