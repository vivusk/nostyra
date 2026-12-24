//! The borders of memories, and code in unusual ones.

use crate::ops_memory::{load_list, store_list};
use crate::test_programs::{console, set, word, STOP};

#[test]
fn code_in_video_memory_is_replaced() {
    let call = [0xE1A0_E00F, 0xE12F_FF16]; // MOV LR,PC; BX R6
    let code = [
        &[0xE3A0_2402][..], // MOV R2,#0x2000000
        &set(6, 0x0601_0000),
        &set(0, 0xE3A0_5001), // MOV R5,#1
        &[0xE586_0000],
        &set(0, 0xE12F_FF1E), // BX LR
        &[0xE586_0004],
        &call,
        &[0xE582_5000],
        &set(0, 0xE3A0_5002), // MOV R5,#2
        &[0xE586_0000],
        &call,
        &[0xE582_5004, STOP],
    ]
    .concat();
    let mut m = console(b"", &code);
    m.run_frame(0, true);
    assert_eq!([0, 4].map(|at| word(&mut m, at)), [1, 2]);
}

/// Every place from which a list of all registers passes the end.
#[test]
fn lists_go_on_at_the_start_of_the_same_memory() {
    for (end, mirror) in [(0x0300_8000, 0x0300_0000), (0x0204_0000, 0x0200_0000)] {
        for place in 1..17 {
            let mut m = console(b"", &[STOP]);
            let registers: [u32; 16] = std::array::from_fn(|i| i as u32 + 1);
            m.cpu.r = registers;
            let (time, clock) = (m.time, m.time.clock);
            let start = end - 4 * place;
            store_list(&mut m, start, 0xFFFF, time);
            for i in 0..16 {
                let at = if i < place { start } else { mirror - 4 * place } + 4 * i;
                assert_eq!(m.read32(at, clock), i + 1, "{start:#x}");
            }
            let others = m.work_ram().iter().filter(|&&byte| byte != 0).count();
            assert_eq!(others, 16, "{start:#x}");
            m.cpu.r.fill(0);
            load_list(&mut m, start, 0xFFFF, time);
            assert_eq!(m.cpu.r, registers, "{start:#x}");
        }
    }
}
