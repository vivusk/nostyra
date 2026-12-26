//! Games of every kind with every chip: what they read, and what is left in the file.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::backup::{
    Backup, ENABLE_WRITES, ERASE_PAGE, ERASE_SECTOR, MOST, PROGRAM, READ, READ_FAST, READ_STATUS,
    WRITE_PAGE,
};
use crate::console::{Console, ARM7, ARM9};
use crate::state_tests::{run, state, Random, LOAD_ROM, SAVE_ROM};

const KIB: usize = 1 << 10;

/// A chip as its data sheet describes it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Kind {
    size: usize,
    /// Bytes of an address.
    width: usize,
    /// The most that one write takes.
    page: usize,
    is_flash: bool,
}

const fn kind(size: usize, width: usize, page: usize, is_flash: bool) -> Kind {
    Kind {
        size,
        width,
        page,
        is_flash,
    }
}

const KINDS: [Kind; 8] = [
    kind(512, 1, 16, false),
    kind(8 * KIB, 2, 32, false),
    kind(64 * KIB, 2, 128, false),
    kind(32 * KIB, 2, 32 * KIB, false),
    kind(128 * KIB, 3, 256, false),
    kind(256 * KIB, 3, 256, true),
    kind(512 * KIB, 3, 256, true),
    kind(1024 * KIB, 3, 256, true),
];

/// How a program is made.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    /// One loop sends everything, another one fetches data: Nintendo's library.
    TwoLoops,
    /// The command comes from a place of its own.
    ThreeLoops,
    /// A piece of program for each byte of the address.
    Unrolled,
    /// Every byte goes through the same function.
    OneFunction,
}

const STYLES: [Style; 4] = [
    Style::TwoLoops,
    Style::ThreeLoops,
    Style::Unrolled,
    Style::OneFunction,
];

/// Where in the program byte `at` of a command comes from.
fn sender(style: Style, at: usize, width: usize, fetches: bool) -> u32 {
    let is_data = at > width;
    let place = match style {
        Style::OneFunction => 0,
        Style::TwoLoops => usize::from(is_data && fetches),
        Style::ThreeLoops if is_data => 2,
        Style::ThreeLoops => at.min(1),
        Style::Unrolled if is_data => 8,
        Style::Unrolled => at,
    };
    0x0380_0000 + 0x20 * place as u32
}

struct Game {
    chip: Backup,
    kind: Kind,
    style: Style,
    /// What the real chip would hold.
    model: Vec<u8>,
    /// Sent before every command to cards with an infrared port.
    is_infrared: bool,
}

impl Game {
    /// Starts with a save file, as the app does it.
    fn new(kind: Kind, style: Style, code: &[u8], file: &[u8]) -> Self {
        let mut chip = Backup::new(code);
        let memory = chip.memory();
        assert!(memory.len() >= file.len());
        memory[..file.len()].copy_from_slice(file);
        let mut model = file.to_vec();
        model.resize(kind.size, 0xFF);
        let is_infrared = code.starts_with(b"I");
        Self {
            chip,
            kind,
            style,
            model,
            is_infrared,
        }
    }

    /// Sends a command. Gives the answers to the data.
    fn send(&mut self, command: u8, address: Option<usize>, data: &[u8], fetches: bool) -> Vec<u8> {
        if self.is_infrared {
            self.chip.exchange(0, 0x0380_1000);
        }
        let width = if address.is_some() {
            self.kind.width
        } else {
            0
        };
        self.chip
            .exchange(command, sender(self.style, 0, width, fetches));
        let address = address.unwrap_or(0).to_be_bytes();
        let address = &address[address.len() - width..];
        let mut answers = Vec::new();
        for (at, &byte) in (1..).zip(address.iter().chain(data)) {
            let answer = self
                .chip
                .exchange(byte, sender(self.style, at, width, fetches));
            if at > width {
                answers.push(answer);
            }
        }
        self.chip.deselect();
        answers
    }

    fn read(&mut self, at: usize, size: usize) {
        // The smallest chip has a command for each half.
        let command = if self.kind.width == 1 && at >= 0x100 {
            READ_FAST
        } else {
            READ
        };
        let got = self.send(command, Some(at), &vec![0; size], true);
        let wanted = &self.model[at..at + size];
        let first = got.iter().zip(wanted).position(|(a, b)| a != b);
        assert!(
            first.is_none(),
            "{:?} {:?}: {size} from {at:X}, {first:?}",
            self.kind,
            self.style
        );
    }

    /// Within a page.
    fn write(&mut self, at: usize, data: &[u8]) {
        self.send(ENABLE_WRITES, None, &[], false);
        assert_eq!(self.send(READ_STATUS, None, &[0], true)[0] & 3, 2);
        let is_upper = self.kind.width == 1 && at >= 0x100;
        let command = if self.kind.is_flash || is_upper {
            WRITE_PAGE
        } else {
            PROGRAM
        };
        self.send(command, Some(at), data, false);
        self.model[at..at + data.len()].copy_from_slice(data);
    }

    fn write_any(&mut self, mut at: usize, mut data: &[u8]) {
        while !data.is_empty() {
            let size = data.len().min(self.kind.page - at % self.kind.page);
            self.write(at, &data[..size]);
            at += size;
            data = &data[size..];
        }
    }
}

fn noise(random: &mut Random, size: usize) -> Vec<u8> {
    (0..size).map(|_| random.next() as u8).collect()
}

/// Looks for a save, reads it, and saves some times.
fn play(game: &mut Game, random: &mut Random, saves: usize) {
    game.read(0, 1);
    let slot = (game.kind.size / 4).min(0x3000);
    let block = 256.min(slot);
    for at in (0..slot).step_by(block) {
        game.read(at, block);
    }
    for save in 0..saves {
        let data = noise(random, slot);
        // The last one lies at the end.
        let at = if save % 2 == 0 {
            0
        } else {
            game.kind.size - slot
        };
        game.write_any(at, &data);
        for from in (at..at + slot).step_by(block) {
            game.read(from, block);
        }
    }
}

#[test]
fn every_chip_keeps_what_every_program_writes() {
    let mut random = Random(1);
    for kind in KINDS {
        for style in STYLES {
            for code in [b"????", b"I???"] {
                let mut game = Game::new(kind, style, code, &[]);
                play(&mut game, &mut random, 3);
                let file = game.chip.memory().to_vec();
                assert!(file == game.model, "{kind:?} {style:?}: {}", file.len());
                // The next day.
                let mut game = Game::new(kind, style, code, &file);
                play(&mut game, &mut random, 2);
                assert!(game.chip.memory() == game.model, "{kind:?} {style:?} again");
            }
        }
    }
}

/// Quitting at any moment leaves a file from which everything can be read again.
#[test]
fn no_moment_loses_a_part_of_the_file() {
    let mut random = Random(2);
    for kind in KINDS {
        for style in STYLES {
            let file = noise(&mut random, kind.size);
            let mut game = Game::new(kind, style, b"????", &file);
            assert_eq!(game.chip.len(), MOST);
            let size = 256.min(kind.size / 4);
            let commands = [
                (READ, Some(0), vec![0; 1], true),
                (READ, Some(size), vec![0; size], true),
                (READ_STATUS, None, vec![0], true),
                (ENABLE_WRITES, None, vec![], false),
            ];
            for (command, address, data, fetches) in commands {
                let width = if address.is_some() { kind.width } else { 0 };
                let mut bytes = vec![command];
                let address = address.unwrap_or(0).to_be_bytes();
                bytes.extend(&address[address.len() - width..]);
                bytes.extend(data);
                for (at, byte) in bytes.into_iter().enumerate() {
                    game.chip.exchange(byte, sender(style, at, width, fetches));
                    // Nothing has changed: nothing is written either.
                    assert_eq!(game.chip.len(), MOST);
                }
                game.chip.deselect();
                assert!(game.chip.memory()[..kind.size] == file);
            }
            let write = if kind.is_flash { WRITE_PAGE } else { PROGRAM };
            for at in 0..=kind.width + 8 {
                let byte = if at == 0 { write } else { 0 };
                game.chip
                    .exchange(byte, sender(style, at, kind.width, false));
                let now = game.chip.memory();
                assert!(now.len() >= kind.size, "{kind:?} {style:?} after byte {at}");
                assert!(now[8..kind.size] == file[8..]);
            }
            game.chip.deselect();
            assert_eq!(game.chip.len(), kind.size, "{kind:?} {style:?}");
        }
    }
}

/// A small save in a large chip, and nothing beyond it touched.
#[test]
fn the_file_is_never_shorter_than_what_it_holds() {
    for kind in KINDS {
        let mut file = vec![0xFF; kind.size];
        file[kind.size - 1] = 0;
        let mut game = Game::new(kind, Style::TwoLoops, b"????", &file);
        game.read(0, 16);
        game.write(0, &[1; 16]);
        assert!(game.chip.memory() == game.model, "{kind:?}");
    }
}

#[test]
fn flash_is_erased_before_it_is_programmed() {
    let mut chip = Game::new(KINDS[5], Style::TwoLoops, b"????", &[]);
    let mut write = |command, data: &[u8]| {
        chip.send(ENABLE_WRITES, None, &[], false);
        chip.send(command, Some(0x100), data, false);
        chip.send(READ, Some(0x100), &[0], true)[0]
    };
    assert_eq!(write(WRITE_PAGE, &[0xF0]), 0xF0);
    assert_eq!(write(PROGRAM, &[0x3C]), 0x30);
    assert_eq!(write(WRITE_PAGE, &[0x3C]), 0x3C);
    assert_eq!(write(ERASE_PAGE, &[]), 0xFF);
    assert_eq!(write(PROGRAM, &[0x3C]), 0x3C);
    assert_eq!(write(ERASE_SECTOR, &[]), 0xFF);
}

#[test]
fn commands_that_change_come_first() {
    for command in [ERASE_PAGE, ERASE_SECTOR, WRITE_PAGE, PROGRAM] {
        for style in STYLES {
            let mut game = Game::new(KINDS[5], style, b"????", &[]);
            game.send(ENABLE_WRITES, None, &[], false);
            let is_erase = matches!(command, ERASE_PAGE | ERASE_SECTOR);
            let data = vec![0x42; if is_erase { 0 } else { 64 }];
            game.send(command, Some(0x1_2300), &data, false);
            game.model[0x1_2300..0x1_2300 + data.len()].copy_from_slice(&data);
            game.read(0x1_2300, 64);
        }
    }
}

#[test]
fn writes_need_permission() {
    let mut game = Game::new(KINDS[1], Style::TwoLoops, b"????", &[]);
    game.read(0, 1);
    game.send(PROGRAM, Some(0), &[1, 2], false);
    game.read(0, 2);
    game.write(0, &[1, 2]);
    assert_eq!(game.send(READ_STATUS, None, &[0], true), [0]);
}

/// Before anything is known about the chip, and with the command, the address and the data from
/// one place in the program.
#[test]
fn the_first_access_may_write_a_whole_page() {
    for filled in [0x42, 0xFF] {
        for size in (8..=256).step_by(8) {
            let file = vec![filled; 512 * KIB];
            let mut game = Game::new(KINDS[6], Style::OneFunction, b"????", &file);
            game.send(ENABLE_WRITES, None, &[], false);
            game.send(WRITE_PAGE, Some(0x2_0000), &vec![7; size], false);
            game.model[0x2_0000..][..size].fill(7);
            let file = game.chip.memory();
            assert!(file == &game.model[..file.len()], "{size} on {filled:X}");
            assert!(file.len() > 0x2_0000);
        }
    }
}

/// "Over the Hedge" asks for a chip of 8 KiB first and then uses one of 512 bytes.
#[test]
fn a_game_may_try_another_chip_first() {
    let mut game = Game::new(KINDS[1], Style::TwoLoops, b"????", &[7; 512]);
    game.send(READ, Some(0), &[0; 4], true);
    game.kind = KINDS[0];
    game.model.truncate(512);
    play(&mut game, &mut Random(3), 2);
    assert_eq!(game.chip.memory().len(), 512);
}

#[test]
fn the_infrared_port_answers_for_itself() {
    let mut chip = Backup::new(b"IRBJ");
    chip.exchange(8, 0);
    assert_eq!(chip.exchange(0, 0), 0xAA);
    chip.deselect();
    // Nothing has been received.
    let received = [1, 0, 0].map(|byte| chip.exchange(byte, 0));
    assert_eq!(received[1..], [0, 0]);
    assert_eq!(chip.received, 0);
}

fn send(chip: &mut Backup, command: u8, address: &[u8], data: &[u8]) -> Vec<u8> {
    chip.exchange(command, 0x100);
    for &byte in address {
        chip.exchange(byte, 0x100);
    }
    let answer = data
        .iter()
        .map(|&byte| chip.exchange(byte, 0x200))
        .collect();
    chip.deselect();
    answer
}

#[test]
fn a_state_has_the_whole_save_and_always_one_size() {
    let mut a = Console::start(LOAD_ROM).unwrap();
    a.card.backup.memory().fill(0x42);
    let size = state(&mut a).len();
    for address in [&[0, 0][..], &[0, 0, 0], &[8, 0, 0]] {
        send(&mut a.card.backup, READ, address, &[0]);
        assert_eq!(state(&mut a).len(), size);
    }
    let saved = state(&mut a);
    let mut b = Console::start(LOAD_ROM).unwrap();
    assert!(b.load_state(&saved));
    for console in [&mut a, &mut b] {
        assert_eq!(
            send(&mut console.card.backup, READ, &[0xF, 0xFF, 0xFF], &[0]),
            [0x42]
        );
    }
}

/// In the middle of a command, before the chip is known.
#[test]
fn a_state_goes_on_in_the_middle_of_a_command() {
    for style in STYLES {
        for cut in 0..12 {
            let mut a = Console::start(LOAD_ROM).unwrap();
            for (at, byte) in a.card.backup.memory().iter_mut().enumerate().take(0x8000) {
                *byte = (at >> 5) as u8 ^ at as u8;
            }
            let mut b = Console::start(LOAD_ROM).unwrap();
            for at in 0..20 {
                let byte = [READ, 1, 2, 0].get(at).copied().unwrap_or(0);
                if at == cut {
                    let saved = state(&mut a);
                    assert!(b.load_state(&saved));
                }
                let sender = sender(style, at, 2, true);
                let answer = a.card.backup.exchange(byte, sender);
                if at >= cut {
                    assert_eq!(b.card.backup.exchange(byte, sender), answer);
                }
            }
        }
    }
}

#[test]
fn a_state_of_another_game_is_refused() {
    let mut a = Console::start(SAVE_ROM).unwrap();
    let saved = state(&mut a);
    let mut b = Console::start(LOAD_ROM).unwrap();
    b.card.backup.memory()[0] = 0x42;
    assert!(!b.load_state(&saved));
    assert_eq!(b.card.backup.memory()[0], 0x42);
    assert!(b.message.unwrap().contains("another game"));
}

/// Programs end a command by switching the slot off.
#[test]
fn switching_the_slot_off_ends_a_command() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    let side = if console.owns_card(ARM9) { ARM9 } else { ARM7 };
    let mut transfer = |bytes: &[u8]| {
        console.write_card(side, 0x1A0, 0xA040, 0xFFFF, 0);
        let exchange = |&byte: &u8| {
            console.write_card(side, 0x1A0, u32::from(byte) << 16, 0xFFFF_0000, 0);
            (console.read_card(side, 0x1A0, 0) >> 16) as u8
        };
        let answers: Vec<u8> = bytes.iter().map(exchange).collect();
        console.write_card(side, 0x1A0, 0x40, 0xFFFF, 0);
        answers
    };
    transfer(&[ENABLE_WRITES]);
    assert_eq!(transfer(&[READ_STATUS, 0])[1], 2);
}

/// Files with and without the unused end of the card are the same card.
#[test]
fn trimming_keeps_the_number_of_the_card() {
    let mut whole = LOAD_ROM.to_vec();
    whole[0x14] = 6;
    let trimmed = Console::start(&whole).unwrap();
    whole.resize(8 << 20, 0xFF);
    let whole = Console::start(&whole).unwrap();
    assert_eq!((whole.card.number, trimmed.card.number), (0x07C2, 0x07C2));
    assert_eq!(whole.card.game, trimmed.card.game);
}

/// To find out how large the chip is.
#[test]
fn a_look_behind_the_end_does_not_stop_a_game_from_saving() {
    for size in [256 * KIB, 512 * KIB, MOST] {
        let mut chip = Backup::new(b"BABC");
        chip.memory()[..size].fill(0x42);
        for (address, count) in [
            ([0x10, 0, 0], 1),
            ([0x1F, 0xFF, 0xF0], 8),
            ([0xF, 0xFF, 0], 264),
        ] {
            send(&mut chip, READ, &address, &vec![0; count]);
        }
        chip.reset();
        send(&mut chip, ENABLE_WRITES, &[], &[]);
        send(&mut chip, WRITE_PAGE, &[0, 0, 0], &[7; 16]);
        assert_eq!(chip.memory()[..17], [&[7; 16][..], &[0x42]].concat());
        assert!(!chip.refuses_now());
    }
}

#[test]
fn a_game_with_a_chip_that_is_too_large_says_so_once() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    let chip = &mut console.card.backup;
    send(chip, READ, &[0x10, 0, 0], &[0; 16]);
    send(chip, ENABLE_WRITES, &[], &[]);
    let mut messages = || {
        send(&mut console.card.backup, WRITE_PAGE, &[0, 0, 0], &[7; 16]);
        send(&mut console.card.backup, ENABLE_WRITES, &[], &[]);
        run(&mut console, 1, false);
        console.message.take()
    };
    assert!(messages().unwrap().contains("cannot save"));
    assert_eq!(messages(), None);
}

#[test]
fn any_bytes_do_no_harm() {
    let mut random = Random(4);
    for _ in 0..3000 {
        let mut chip = Backup::new(b"????");
        for _ in 0..40 {
            let command = random.next() as usize % 13;
            let command = [1, 2, 3, 4, 5, 6, 6, 0xA, 0xB, 0x9F, 0xD8, 0xDB, 2][command];
            for at in 0..random.next() % 12 {
                let byte = if at == 0 {
                    command
                } else {
                    random.next() as u8
                };
                chip.exchange(byte, random.next() % 3);
            }
            chip.deselect();
        }
        let size = chip.memory().len();
        assert!(size.is_power_of_two() && (512..=MOST).contains(&size));
    }
}

/// The console is switched off and on while a game reads. The first thing the game does then is
/// to ask for permission to write.
#[test]
fn a_reset_ends_a_command() {
    for style in STYLES {
        for cut in 1..60 {
            let mut chip = Backup::new(b"BABC");
            chip.memory()[..8 * KIB].fill(0x42);
            for at in 0..cut {
                let byte = [READ, 0, 0x40].get(at).copied().unwrap_or(0);
                chip.exchange(byte, sender(style, at, 2, true));
            }
            chip.reset();
            send(&mut chip, ENABLE_WRITES, &[], &[]);
            let is_whole = chip.memory()[..8 * KIB].iter().all(|&byte| byte == 0x42);
            assert!(is_whole, "{style:?}, after {cut} bytes");
        }
    }
}

/// Chips of 8 MiB are not there. What a game with such a chip writes must not end up in other
/// places, and a file that somebody brings along stays as it is.
#[test]
fn flash_that_is_too_large_is_left_alone() {
    let mut chip = Backup::new(b"BABC");
    let file = noise(&mut Random(5), MOST);
    chip.memory().copy_from_slice(&file);
    let far = [0x10, 0, 0];
    assert_eq!(send(&mut chip, READ, &[0, 0, 0], &[0]), file[..1]);
    assert_eq!(send(&mut chip, READ, &far, &[0]), [0xFF]);
    for address in [far, [0, 0, 0], [0x7F, 0xFF, 0]] {
        for (command, data) in [
            (WRITE_PAGE, &[7; 16][..]),
            (PROGRAM, &[7]),
            (ERASE_PAGE, &[]),
        ] {
            send(&mut chip, ENABLE_WRITES, &[], &[]);
            send(&mut chip, command, &address, data);
            assert!(*chip.memory() == file[..], "{command:X} at {address:X?}");
        }
    }
}
