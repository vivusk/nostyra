//! A damaged state is refused, or the machine goes on somehow. Random damage nearly always
//! hits one of the memories, where every value is good, so that these tests leave them out.

use std::ops::Range;
use std::path::Path;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::console::Console;

fn console() -> Console {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/roms/nostyra-test-dc-load.elf"
    );
    Console::open(Path::new(path)).unwrap_or_else(|error| panic!("{error}"))
}

pub fn step(console: &mut Console) {
    let outputs = Outputs {
        video: true,
        audio: true,
    };
    console.step(&Input::NONE, outputs);
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// More than all numbers of any part of the machine together.
const MOST_FIELDS: usize = 0x5000;

/// The places of a state that belong to no memory.
fn small_fields(console: &mut Console) -> Vec<Range<usize>> {
    const MARK: [u8; 16] = *b"here is a memory";
    let bus = &mut console.bus;
    let memories = [
        &mut console.memory.ram[..],
        &mut bus.pvr.vram.data[..],
        &mut bus.maple.cards[0].data[..],
        &mut bus.aica.ram.0[..],
        &mut bus.flash[..],
        &mut bus.own_cache[..],
    ];
    // Two halves of pictures come between video memory and the card: a lot of dots.
    let sizes = memories.map(|memory| {
        memory[..16].copy_from_slice(&MARK);
        memory.len()
    });
    let state = state(console);
    let (mut from, mut fields) = (0, Vec::new());
    for size in sizes {
        let at = state[from..].windows(16).position(|part| part == MARK);
        let at = from + at.unwrap_or_else(|| panic!("a memory is not where it was"));
        fields.push(from.max(at.saturating_sub(MOST_FIELDS))..at);
        from = at + size;
    }
    fields.push(from..state.len());
    fields
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 8
    }
}

/// Longer with `NOISE=5000`.
#[test]
fn damaged_numbers_do_no_harm() {
    let mut console = console();
    (0..10).for_each(|_| step(&mut console));
    let good = state(&mut console);
    let mut parts = small_fields(&mut console);
    parts.retain(|part| !part.is_empty());
    let rounds = std::env::var("NOISE").ok().and_then(|n| n.parse().ok());
    let mut random = Random(0x000D_A3A6_ED57);
    for _ in 0..rounds.unwrap_or(300) {
        let mut damaged = good.clone();
        for _ in 0..1 + random.next() % 4 {
            let part = &parts[random.next() as usize % parts.len()];
            // Registers fill most of a part, and numbers of the machine come at its ends.
            let near = part.len() >> (random.next() % 8);
            let at = random.next() as usize % near.max(1);
            let at = match random.next() % 2 {
                0 => part.start + at,
                _ => part.end - 1 - at,
            };
            let size = 1 << (random.next() % 4);
            let value = match random.next() % 5 {
                0 => 0,
                1 => u64::MAX,
                2 => u64::MAX >> 1,
                3 => 1 << (random.next() % 64),
                _ => random.next(),
            };
            if let Some(place) = damaged.get_mut(at..at + size) {
                place.copy_from_slice(&value.to_le_bytes()[..size]);
            }
        }
        if console.load_state(&damaged) {
            step(&mut console);
            step(&mut console);
        }
    }
    assert!(console.load_state(&good));
}

#[test]
fn times_far_away_do_not_stop_the_machine() {
    let mut console = console();
    (0..10).for_each(|_| step(&mut console));
    let good = state(&mut console);
    for time in [0, 1, 1 << 40, 1 << 62, u64::MAX] {
        let damages: [fn(&mut Console, u64); 5] = [
            |console, time| console.clock = time,
            |console, time| console.bus.due.fill(time),
            |console, time| console.bus.next_event = time,
            |console, time| console.bus.now = time,
            |console, time| (console.clock, console.bus.now) = (time, !time),
        ];
        for damage in damages {
            assert!(console.load_state(&good));
            damage(&mut console, time);
            let damaged = state(&mut console);
            assert!(console.load_state(&damaged));
            for _ in 0..3 {
                step(&mut console);
            }
        }
    }
}
