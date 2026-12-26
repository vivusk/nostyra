//! The drawing thread must not make any difference, whatever the machine does meanwhile.

use nostyra_core_kit::{Input, Machine, Memory, Outputs, SavedState};

use crate::console::Console;
use crate::state_tests::{state, LOAD, SMALL};

fn pair(rom: &[u8]) -> [Console; 2] {
    let mut consoles = [Console::new(rom).unwrap(), Console::new(rom).unwrap()];
    // Not `draw_on_a_thread`, which wants a second processor.
    consoles[1].rdp.helper = crate::rdp_helper::Helper::start();
    assert!(consoles[1].draws_on_a_thread());
    consoles
}

fn assert_same_state([one, two]: &mut [Console; 2], when: &str) {
    let (one, two) = (state(one), state(two));
    let place = one.iter().zip(&two).position(|(a, b)| a != b);
    assert!(place.is_none(), "{when}: the states differ at {place:?}");
}

#[test]
fn a_program_runs_the_same_with_and_without_a_thread() {
    for rom in [SMALL, LOAD] {
        let mut consoles = pair(rom);
        for frame in 0..90 {
            let [one, two] = &mut consoles;
            for console in [&mut *one, &mut *two] {
                let outputs = Outputs {
                    // Without a picture nothing has to be brought back.
                    video: frame % 5 != 4,
                    audio: true,
                };
                console.run_frame(&Input::NONE, outputs);
            }
            assert!(one.picture().pixels == two.picture().pixels);
            assert!(one.audio() == two.audio());
            if frame % 7 == 6 {
                assert!(one.memory(Memory::Work) == two.memory(Memory::Work));
            }
            if frame % 17 == 16 {
                assert_same_state(&mut consoles, "in between");
            }
        }
        assert_same_state(&mut consoles, "at the end");
    }
}

struct Chance(u32);

impl Chance {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, end: u32) -> u32 {
        (self.next() >> 4) % end
    }

    fn word(&mut self) -> u64 {
        u64::from(self.next()) << 32 | u64::from(self.next())
    }
}

/// Everything happens in this much RAM, so that all get in each other's way.
const ARENA: u32 = 0x1_0000;
const LIST: u32 = 0x4_0000;

/// A command that does something, with settings by chance.
fn command(chance: &mut Chance) -> Vec<u64> {
    let place = |chance: &mut Chance| u64::from(chance.below(ARENA));
    let code: u64 = [
        0x08, 0x0A, 0x0C, 0x0D, 0x0F, 0x0F, 0x24, 0x25, 0x2D, 0x2F, 0x2F, 0x30, 0x33, 0x34, 0x35,
        0x35, 0x36, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3C, 0x3D, 0x3D, 0x3E, 0x3F, 0x3F, 0x32, 0x2E,
        0x2A, 0x2B, 0x2C,
    ][chance.below(33) as usize];
    let mut words = vec![0; crate::rdp_pipeline::length(code << 56)];
    words.fill_with(|| chance.word());
    let corners = |chance: &mut Chance, limit: u32| {
        let (x, y) = (chance.below(limit), chance.below(limit));
        let (right, bottom) = (x + chance.below(limit), y + chance.below(limit));
        u64::from(right) << 44 | u64::from(bottom) << 32 | u64::from(x) << 12 | u64::from(y)
    };
    match code {
        0x08..=0x0F => {
            let mut y = [0; 3].map(|_| u64::from(chance.below(200)));
            y.sort_unstable();
            words[0] = words[0] & 0x00FF_0000_0000_0000 | y[2] << 32 | y[1] << 16 | y[0];
            for edge in &mut words[1..4] {
                let x = u64::from(chance.below(60 << 16));
                let slope = chance.next() as i32 >> 14;
                *edge = x << 32 | u64::from(slope as u32);
            }
        }
        0x24 | 0x25 | 0x36 => words[0] = corners(chance, 200) | words[0] & 7 << 24,
        // Its corners are the other way round.
        0x2D => {
            let word = corners(chance, 200);
            words[0] = word >> 32 | (word & 0xFF_FFFF) << 32 | words[0] & 3 << 24;
        }
        0x30 | 0x32..=0x34 => {
            let word = corners(chance, 100);
            words[0] = word >> 32 | (word & 0xFF_FFFF) << 32 | words[0] & 7 << 24;
        }
        0x3D..=0x3F => {
            let (size, width) = (chance.below(4), chance.below(80));
            words[0] = u64::from(size) << 51 | u64::from(width) << 32 | place(chance);
        }
        _ => {}
    }
    words[0] = words[0] & !(0xFF << 56) | code << 56;
    words
}

/// Gives both the same commands, in RAM. Now and then the end of a list.
fn draw(consoles: &mut [Console; 2], chance: &mut Chance, now: u64) {
    let mut words: Vec<u64> = (0..=chance.below(12))
        .flat_map(|_| command(chance))
        .collect();
    if chance.below(4) == 0 {
        words.push(0x29 << 56);
    }
    for console in consoles {
        for (n, word) in words.iter().enumerate() {
            let at = 0x8000_0000 + LIST + n as u32 * 8;
            console.store_slowly(at, 8, *word, now).unwrap();
        }
        console.write_dpc(0, LIST, now);
        console.write_dpc(1, LIST + words.len() as u32 * 8, now);
    }
}

#[test]
fn others_can_use_the_memory_that_is_drawn_on() {
    let rounds = if cfg!(debug_assertions) { 6000 } else { 60_000 };
    for seed in [1, 0x1234_5678] {
        let mut chance = Chance(seed);
        let mut consoles = pair(SMALL);
        for console in &mut consoles {
            let mut fill = Chance(77);
            for at in (0..ARENA).step_by(4) {
                console.ram.write32(at, fill.next());
            }
        }
        for round in 0..rounds {
            let now = round * 100;
            let (at, value) = (chance.below(ARENA), chance.word());
            let size = 1 << chance.below(4);
            let place = 0x8000_0000 + (at & !(size - 1));
            match chance.below(8) {
                0..=3 => draw(&mut consoles, &mut chance, now),
                4 => {
                    let [one, two] = consoles
                        .each_mut()
                        .map(|console| console.load_slowly(place, size, now));
                    assert_eq!(
                        one.ok(),
                        two.ok(),
                        "round {round}: read {size} at {place:x}"
                    );
                }
                5 => consoles.iter_mut().for_each(|console| {
                    console.store_slowly(place, size, value, now).unwrap();
                }),
                // The RSP copies some rows, to RAM or from there.
                6 => {
                    let rows = chance.next() & 0x00F0_3FF8;
                    let register = 2 + chance.below(2);
                    for console in &mut consoles {
                        console.write_sp(0, at & 0xFF8, now);
                        console.write_sp(1, at, now);
                        console.write_sp(register, rows, now);
                    }
                    let [one, two] = &consoles;
                    assert!(
                        one.rsp.core.dmem == two.rsp.core.dmem,
                        "round {round}: the RSP reads"
                    );
                }
                _ if round % 16 == 0 => assert_same_state(&mut consoles, "in between"),
                _ => {
                    // What the VI shows is looked at while others go on.
                    for console in &mut consoles {
                        let settings = [
                            (0, 0x1_0000 | (value as u32 & 0x31F) | 2),
                            (1, at & !7),
                            (2, 64),
                            (9, 0x40 << 16 | 0xC0),
                            (10, 0x20 << 16 | 0x90),
                            (12, 0x200),
                            (13, 0x400),
                        ];
                        for (register, value) in settings {
                            console.write_vi(register, value, now);
                        }
                        console.draw_screen();
                    }
                    let [one, two] = &mut consoles;
                    assert!(one.vi.pixels == two.vi.pixels, "round {round}: the picture");
                }
            }
        }
        assert_same_state(&mut consoles, "at the end");
    }
}

#[test]
fn a_state_can_be_loaded_while_something_is_drawn() {
    let mut chance = Chance(99);
    let mut consoles = pair(SMALL);
    let start = state(&mut consoles[0]);
    for _ in 0..20 {
        (0..20).for_each(|_| draw(&mut consoles, &mut chance, 0));
        for console in &mut consoles {
            assert!(console.load_state(&start));
        }
        draw(&mut consoles, &mut chance, 0);
        assert_same_state(&mut consoles, "after loading");
        (0..20).for_each(|_| draw(&mut consoles, &mut chance, 0));
        consoles.iter_mut().for_each(Machine::reset);
        draw(&mut consoles, &mut chance, 0);
        assert_same_state(&mut consoles, "after a reset");
    }
}

#[test]
fn the_thread_can_be_switched_on_and_off() {
    let mut chance = Chance(5);
    let mut consoles = pair(SMALL);
    for round in 0..40 {
        (0..20).for_each(|_| draw(&mut consoles, &mut chance, 0));
        consoles[1].draw_on_a_thread(round % 2 == 1);
    }
    assert_same_state(&mut consoles, "at the end");
}

/// The game is closed: nobody waits for the rest of the pictures, and nothing hangs.
#[test]
fn a_game_can_end_while_something_is_drawn() {
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut chance = Chance(3);
        for length in 0..60 {
            let mut consoles = pair(SMALL);
            (0..length).for_each(|_| draw(&mut consoles, &mut chance, 0));
        }
        done.send(()).unwrap();
    });
    let limit = std::time::Duration::from_secs(60);
    ended.recv_timeout(limit).expect("the end takes too long");
}

/// The end of one picture and the beginning of the next lie on the same page. Conker's Bad Fur
/// Day looks at a number between the two in every frame.
#[test]
fn room_between_two_pictures_is_not_waited_for() {
    let mut consoles = pair(SMALL);
    let page = 0x3000;
    for console in &mut consoles {
        console.ram.write32(page + 0x2FC, 0x1234_5678);
        let commands = [
            0x2D << 56 | 256 << 12 | 256,
            0x2F << 56 | 3 << 52,
            // The first one ends at 0x2C0 of the page, the second one begins at 0x300.
            0x3F << 56 | 2 << 51 | 31 << 32 | u64::from(page - 0x140),
            0x37 << 56 | 0xAAAA_AAAA,
            0x36 << 56 | 124 << 44 | (16 * 4 - 1) << 32,
            0x3F << 56 | 2 << 51 | 31 << 32 | u64::from(page + 0x300),
            0x37 << 56 | 0xBBBB_BBBB,
            0x36 << 56 | 124 << 44 | (16 * 4 - 1) << 32,
        ];
        for (at, command) in (LIST..).step_by(8).zip(commands) {
            console.ram.write32(at, (command >> 32) as u32);
            console.ram.write32(at + 4, command as u32);
        }
        console.write_dpc(0, LIST, 0);
        console.write_dpc(1, LIST + 8 * 8, 0);
    }
    let waits = |console: &Console| console.rdp.helper.as_ref().unwrap().waits;
    let console = &mut consoles[1];
    let mut read = |at: u32| {
        console.before_read(at);
        (console.ram.read32(at), waits(console))
    };
    assert_eq!(read(page + 0x2FC), (0x1234_5678, 0));
    assert_eq!(read(page + 0x2BC), (0xAAAA_AAAA, 1));
    // The rest of the page is still away, or came along.
    assert_eq!(read(page + 0x300).0, 0xBBBB_BBBB);
    assert_same_state(&mut consoles, "afterwards");
}

/// The thread is sent away and comes back, in the middle of everything.
#[test]
fn the_thread_can_rest() {
    let mut chance = Chance(8);
    let mut consoles = pair(SMALL);
    for round in 0..60 {
        (0..10).for_each(|_| draw(&mut consoles, &mut chance, 0));
        consoles[1].change_who_draws();
        assert_eq!(consoles[1].rdp.helper.is_some(), round % 2 == 1);
        assert!(consoles[1].draws_on_a_thread());
        if round % 7 == 0 {
            assert_same_state(&mut consoles, "in between");
        }
    }
    assert_same_state(&mut consoles, "at the end");
}

/// As achievements read, through a pointer into RAM: only what was prepared is waited for.
#[test]
fn a_part_of_the_memory_can_be_read_in_the_middle_of_a_picture() {
    let mut chance = Chance(21);
    let mut consoles = pair(SMALL);
    let waits = |console: &Console| {
        let helper = console.rdp.helper.as_ref();
        helper.unwrap().waits
    };
    let mut has_waited = 0;
    for round in 0..3000 {
        draw(&mut consoles, &mut chance, 0);
        // Every frame asks where the memory is.
        let before = waits(&consoles[1]);
        assert_eq!(consoles[1].memory_place(Memory::Work).len(), 8 << 20);
        consoles[1].memory_place(Memory::Battery);
        assert_eq!(waits(&consoles[1]), before, "for nothing");
        for _ in 0..3 {
            let (at, length) = (chance.below(ARENA) as usize, chance.below(9) as usize);
            // Often from one page into the next.
            let at = if at % 2 == 0 { at | 0xFFC } else { at };
            let [one, two] = consoles.each_mut().map(|console| {
                console.prepare_memory(Memory::Work, at..at + length);
                console.memory_place(Memory::Work)[at..at + length].to_vec()
            });
            assert!(one == two, "round {round}: {length} at {at:x}");
        }
        has_waited += waits(&consoles[1]) - before;
    }
    assert!(has_waited > 500, "nothing was away: {has_waited}");
    // Who asks for all of it still gets all of it.
    draw(&mut consoles, &mut chance, 0);
    let [one, two] = &mut consoles;
    assert!(one.memory(Memory::Work) == two.memory(Memory::Work));
}

/// The thread may come back minutes later. What was waited for when it was sent away says
/// nothing about the first frame then.
#[test]
fn times_of_a_resting_thread_are_forgotten() {
    let mut chance = Chance(8);
    let mut consoles = pair(SMALL);
    (0..400).for_each(|_| draw(&mut consoles, &mut chance, 0));
    consoles[1].change_who_draws();
    consoles[1].change_who_draws();
    let helper = consoles[1].rdp.helper.as_mut().unwrap();
    assert_eq!(helper.take_times(), Default::default());
}

/// Also when nobody looks at the pictures, as in fast forward, the thread can be too slow.
#[test]
fn waiting_for_room_counts_as_waiting() {
    let mut console = Console::new(SMALL).unwrap();
    let mut helper = crate::rdp_helper::Helper::start().unwrap();
    let mut send = |command: u64| {
        helper.command(&[command], &mut console.rdp.pipeline, &mut console.ram);
    };
    let picture = 0x10_0000;
    send(0x3F << 56 | 2 << 51 | 319 << 32 | picture);
    send(0x2D << 56 | 1280 << 12 | 960);
    send(0x2F << 56 | 15 << 36 | 1 << 14);
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        send(0x36 << 56 | 1276 << 44 | 956 << 32);
        send(0x29 << 56);
    }
    let took = start.elapsed();
    let (waited, _) = helper.take_times();
    assert!(waited > took / 2, "{waited:?} of {took:?}");
}
