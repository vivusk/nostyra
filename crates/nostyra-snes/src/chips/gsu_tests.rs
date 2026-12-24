//! The fast path of the GSU against its interpreter, on random programs.

use crate::chips::gsu::{Gsu, Memory, OWNS_RAM, OWNS_ROM};
use crate::memory_map::{MEMORY_SIZE, ROM_AT, SRAM_AT};

const ROM_SIZE: usize = 0x1_0000;
const RAM_SIZE: usize = 0x1_0000;

struct Random(u32);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 12) % limit
    }
}

fn memory() -> Box<Memory> {
    vec![0u8; MEMORY_SIZE]
        .into_boxed_slice()
        .try_into()
        .unwrap()
}

fn start(gsu: &mut Gsu, random: &mut Random) {
    gsu.screen_mode = OWNS_ROM | OWNS_RAM | random.below(4) as u8;
    for register in &mut gsu.r[..15] {
        *register = random.below(0x1_0000) as u16;
    }
    gsu.next_pc = random.below(0x1_0000) as u16;
    gsu.r[15] = gsu.next_pc;
    gsu.running = true;
}

/// Everything a program can notice. R15 is left out: between a jump and its delay slot the
/// two keep it differently, and the program counter is `next_pc`.
fn state(gsu: &Gsu) -> impl PartialEq + std::fmt::Debug {
    let flags = [gsu.running, gsu.carry, gsu.overflow, gsu.with];
    let bytes = [gsu.pipeline, gsu.alt, gsu.source, gsu.target, gsu.color];
    let banks = [gsu.program_bank, gsu.rom_bank, gsu.ram_bank, gsu.rom_buffer];
    let words = [
        gsu.next_pc,
        gsu.zero,
        gsu.sign,
        gsu.cache_base,
        gsu.ram_address,
    ];
    let clocks = [gsu.clock, gsu.rom_ready, gsu.ram_ready];
    let registers: Vec<u16> = gsu.r[..15].to_vec();
    (
        registers,
        flags,
        bytes,
        banks,
        words,
        clocks,
        gsu.cache_valid,
    )
}

#[test]
fn steps_do_what_the_interpreter_does() {
    let (mut fast_memory, mut slow_memory) = (memory(), memory());
    let mut slices = 0;
    for seed in 0..300 {
        let mut random = Random(seed * 7919 + 1);
        for at in ROM_AT..ROM_AT + ROM_SIZE {
            // No STOP, and short loops now and then: the cache has to come into play.
            let byte = match random.below(24) {
                0 => 0x3C,
                1 => 0x02,
                _ => 1 + random.below(255) as u8,
            };
            (fast_memory[at], slow_memory[at]) = (byte, byte);
        }
        let ram = SRAM_AT..SRAM_AT + RAM_SIZE;
        fast_memory[ram.clone()].fill(0);
        slow_memory[ram.clone()].fill(0);
        let mut fast = Gsu::new(ROM_SIZE, RAM_SIZE);
        let mut slow = Gsu::new(ROM_SIZE, RAM_SIZE);
        start(&mut fast, &mut Random(seed));
        start(&mut slow, &mut Random(seed));
        for _ in 0..200 {
            let until = 1 + random.below(300) as i32;
            fast.run::<false>(&mut fast_memory, until);
            while slow.running && slow.clock < until {
                slow.interpret(&mut slow_memory);
            }
            assert_eq!(state(&fast), state(&slow), "seed {seed}, slice {slices}");
            if !fast.running {
                break;
            }
            fast.rebase(until);
            slow.rebase(until);
            slices += 1;
        }
        assert!(fast_memory[ram.clone()] == slow_memory[ram], "seed {seed}");
    }
    assert!(slices > 10_000, "only {slices} slices ran");
}
