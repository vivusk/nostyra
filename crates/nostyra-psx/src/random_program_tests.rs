//! Decoded blocks against the plain interpreter, with programs that nobody would write.

use std::collections::HashSet;

use crate::test_programs::{for_each_seed, noisy_console, state, stir, Random};

#[test]
fn decoded_blocks_do_what_the_plain_interpreter_does() {
    for_each_seed(|seed| {
        let mut fast = noisy_console(seed);
        let mut plain = noisy_console(seed);
        plain.is_plain = true;
        let mut random = Random(seed);
        let mut seen = HashSet::new();
        for round in 0..100 {
            let same = random.next();
            for console in [&mut fast, &mut plain] {
                stir(console, &mut Random(same.into()));
            }
            for block in 0..500 {
                fast.run_one_block();
                plain.run_one_block();
                seen.insert(fast.cpu.pc);
                assert_eq!(
                    (fast.cpu.pc, fast.clock, &fast.cpu.r[..32]),
                    (plain.cpu.pc, plain.clock, &plain.cpu.r[..32]),
                    "seed {seed}, round {round}, block {block}"
                );
            }
            let (a, b) = (state(&mut fast), state(&mut plain));
            let differs = a.iter().zip(&b).position(|(a, b)| a != b);
            assert_eq!(differs, None, "seed {seed}, round {round}");
        }
        // Or it was stuck, and the test says nothing.
        assert!(seen.len() > 500, "seed {seed}: only {} places", seen.len());
    });
}
