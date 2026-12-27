use super::*;
use crate::bus::{RAM_BYTES, SCRATCH_BYTES};

const OUT_OF_SCRATCH: u32 = 0x1000_D000;
const INTO_SCRATCH: u32 = 0x1000_D400;

/// Every word of memory tells where it is.
fn console() -> Console {
    let mut console = Console::new();
    for (i, word) in console.memory.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *word = (i as u32 * 4).to_le_bytes();
    }
    console.deadline = 1 << 20;
    console.cpu.slice = 1 << 20;
    console
}

fn start(console: &mut Console, channel: u32, memory: u32, scratch: u32, quads: u32, how: u32) {
    for (register, value) in [(0x10, memory), (0x80, scratch), (0x20, quads), (0, how)] {
        console.write32(channel + register, value);
    }
}

fn scratch(console: &Console, at: usize) -> u32 {
    let bytes = &console.memory[RAM_BYTES..][..SCRATCH_BYTES][at..at + 4];
    bytes
        .iter()
        .rev()
        .fold(0, |all, byte| all << 8 | u32::from(*byte))
}

#[test]
fn the_processor_waits_while_the_scratchpad_is_filled() {
    let mut console = console();
    let begun = console.now();
    // Nobody looks whether the first is over.
    start(&mut console, INTO_SCRATCH, 0x1_0000, 0x100, 0x60, 0x101);
    start(&mut console, INTO_SCRATCH, 0x2_0000, 0x700, 0x60, 0x101);
    assert_eq!(scratch(&console, 0x100), 0x1_0000);
    assert_eq!(scratch(&console, 0x6FC), 0x1_05FC);
    assert_eq!(scratch(&console, 0x700), 0x2_0000);
    assert!(console.now() - begun >= 0x60 * 2);
    // It may be told to share; then a second start does nothing.
    let mut console = self::console();
    console.write32(0x1000_E000, 3);
    start(&mut console, INTO_SCRATCH, 0x1_0000, 0x100, 0x60, 0x101);
    start(&mut console, INTO_SCRATCH, 0x2_0000, 0x700, 0x60, 0x101);
    assert_ne!(scratch(&console, 0x700), 0x2_0000);
}

#[test]
fn interleaving_leaves_stretches_of_memory_out() {
    let mut console = console();
    // Two quadwords moved, three left out.
    console.write32(0x1000_E030, 2 << 16 | 3);
    start(&mut console, INTO_SCRATCH, 0x1_0000, 0, 6, 0x109);
    let seen = [0, 0x10, 0x20, 0x30, 0x40, 0x50].map(|at| scratch(&console, at));
    assert_eq!(
        seen,
        [0, 0x10, 0x50, 0x60, 0xA0, 0xB0].map(|at| 0x1_0000 + at)
    );
    start(&mut console, OUT_OF_SCRATCH, 0x3_0000, 0, 4, 0x108);
    let word = |at: usize| u32::from_le_bytes(console.memory[at..at + 4].try_into().unwrap());
    assert_eq!(
        [0x3_0000, 0x3_0010, 0x3_0020].map(word),
        [0x1_0000, 0x1_0010, 0x3_0020]
    );
    assert_eq!([0x3_0050, 0x3_0060].map(word), [0x1_0050, 0x1_0060]);
}
