//! What the hardware does in corners that games reach and the random programs may miss.

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::fuzz_tests::{rom, state, BOARDS};
use nostyra_core_kit::SavedState;

fn load(file: &[u8], path: Option<&str>) -> Console {
    Console::new(&Cartridge::parse(file, path).unwrap()).unwrap()
}

/// `program` goes to 0x300, where every ROM of the tests starts.
fn with(file: &[u8], program: &[u8]) -> Console {
    let mut console = load(file, None);
    console.work_ram()[0x300..][..program.len()].copy_from_slice(program);
    console
}

/// A program that writes and reads in turn, then stops in a loop.
#[derive(Default)]
struct Program(Vec<u8>);

impl Program {
    fn code(mut self, code: &[u8]) -> Self {
        self.0.extend(code);
        self
    }

    fn write(self, address: u16, value: u8) -> Self {
        let [low, high] = address.to_le_bytes();
        self.code(&[0xA9, value, 0x8D, low, high])
    }

    /// Reads into the zero page.
    fn read(self, address: u16, to: u8) -> Self {
        let [low, high] = address.to_le_bytes();
        self.code(&[0xAD, low, high, 0x85, to])
    }

    fn run(self, file: &[u8]) -> Console {
        let [low, high] = (0x300 + self.0.len() as u16).to_le_bytes();
        let program = self.code(&[0x4C, low, high]).0;
        let mut console = with(file, &program);
        console.run_frame(true);
        console
    }
}

/// The same game with a header that says nothing about sizes and variants.
fn old_header(mut file: Vec<u8>) -> Vec<u8> {
    file[7] &= 0xF0;
    file[8..16].fill(0);
    file
}

/// The MMC1 leaves out the second of two writes in a row. Instructions that change memory
/// make such pairs, but in RAM they are none of its business.
#[test]
fn the_mmc1_only_counts_its_own_writes_in_a_row() {
    let bank = |changed: [u8; 2]| {
        let mut program = Program::default().code(&[0xEE, changed[0], changed[1], 0xA9, 0x03]);
        for _ in 0..5 {
            program = program.code(&[0x8D, 0x00, 0xE0, 0x4A]);
        }
        program.run(&old_header(rom(1, 0, true))).bus.banks.prg[1]
    };
    assert_eq!(bank([0x00, 0x60]), bank([0x10, 0x04]));
}

/// Its reset is never left out.
#[test]
fn the_mmc1_resets_with_the_second_write_in_a_row() {
    let file = rom(1, 0, true);
    let mut board = crate::boards::board(&Cartridge::parse(&file, None).unwrap()).unwrap();
    let mut banks = load(&file, None).bus.banks;
    // Two bits of a number, a pair that resets, then a whole number.
    board.write(0xE000, 1, false);
    board.write(0xE000, 1, false);
    board.write(0xE000, 0, false);
    board.write(0xE000, 0x80, true);
    for bit in 0..5 {
        board.write(0xE000, 5 >> bit & 1, false);
    }
    board.banks(&mut banks);
    assert_eq!(banks.prg[1], banks.rom_page(10));
}

fn mmc6() -> Vec<u8> {
    let mut file = rom(4, 1, true);
    // 1 KiB that the battery keeps.
    file[10] = 0x40;
    file
}

/// StarTropics saves here.
#[test]
fn the_mmc6_keeps_its_own_ram() {
    let mut console = Program::default()
        .write(0x8000, 0x20)
        .write(0xA001, 0xF0)
        .write(0x7000, 0x5A)
        .write(0x7FFF, 0xA5)
        .write(0x6000, 0x77)
        .read(0x7400, 0x20)
        .read(0x73FF, 0x21)
        .read(0x6000, 0x22)
        .run(&mmc6());
    assert_eq!(console.battery_ram().len(), 0x400);
    assert_eq!(console.battery_ram()[0], 0x5A);
    assert_eq!(console.battery_ram()[0x3FF], 0xA5);
    // Nothing is at 0x6000.
    assert_eq!(console.work_ram()[0x20..0x23], [0x5A, 0xA5, 0x60]);
}

#[test]
fn the_mmc6_protects_halves_of_its_ram() {
    let mut console = Program::default()
        // Switched off, it does not listen to the protection register either.
        .write(0xA001, 0xF0)
        .write(0x7000, 0x11)
        .read(0x7000, 0x20)
        .write(0x8000, 0x20)
        .read(0x7000, 0x21)
        // The first half can be read and written, the second reads as 0.
        .write(0xA001, 0x70)
        .write(0x7000, 0x22)
        .write(0x7200, 0x33)
        .read(0x7000, 0x22)
        .read(0x7200, 0x23)
        // Read-only.
        .write(0xA001, 0xA0)
        .write(0x7000, 0x44)
        .read(0x7000, 0x24)
        .run(&mmc6());
    assert_eq!(console.battery_ram()[0], 0x22);
    assert_eq!(console.battery_ram()[0x200], 0);
    assert_eq!(console.work_ram()[0x20..0x25], [0x70, 0x70, 0x22, 0, 0x22]);
}

/// The PPU may only get to the end of the line before the picture because the CPU looks at
/// the status. If that is where the frame gets shorter, the clocks have to know.
#[test]
fn reading_the_status_does_not_lose_the_short_frame() {
    use nostyra_cpu_6502::Bus as _;
    for status_read in [false, true] {
        let mut console = Program::default().run(&rom(0, 0, true));
        while !console.bus.ppu.odd_frame {
            console.run_frame(true);
        }
        let bus = &mut console.bus;
        let at = |bus: &crate::console::Bus, dot| bus.clocks.clock(bus.ppu.pre_render + dot);
        bus.write(0x2001, 0x18, 5);
        let origin = *bus.clocks.origin();
        bus.write(0x2005, 0, at(bus, 300));
        if status_read {
            bus.read(0x2002, at(bus, 340));
        }
        bus.sync_all(at(bus, 400));
        assert_eq!(origin - *bus.clocks.origin(), 1, "read: {status_read}");
    }
}

/// A state is made between two frames and does not say which sprites the last line had.
#[test]
fn no_sprites_are_left_when_a_frame_starts() {
    let mut console = Program::default().write(0x2001, 0x18).run(&rom(0, 0, true));
    // All of them on the last lines.
    console.bus.ppu.oam.fill(236);
    console.bus.ppu.sprite_rows.invalidate();
    console.run_frame(true);
    assert_eq!(console.bus.ppu.sprites.count, 0);
    assert!(!console.bus.ppu.sprites.zero);
}

/// Netplay starts from such a state.
#[test]
fn a_state_from_before_the_first_frame_goes_on_the_same() {
    for path in ["x.nes", "x (Europe).nes"] {
        let file = old_header(rom(0, 0, true));
        let (mut first, mut second) = (load(&file, Some(path)), load(&file, Some(path)));
        let start = state(&mut first);
        assert!(second.load_state(&start));
        assert!(state(&mut second) == start, "{path}");
        for frame in 0..3 {
            first.run_frame(true);
            second.run_frame(true);
            assert!(
                state(&mut first) == state(&mut second),
                "{path}, frame {frame}"
            );
        }
    }
}

/// Better no game than one that cannot load its states. No board here has lines for more.
#[test]
fn cartridges_with_more_ram_than_any_board_are_refused() {
    let new = |sizes: u8| {
        let mut file = rom(5, 0, true);
        file[10] = sizes;
        Console::new(&Cartridge::parse(&file, None).unwrap())
    };
    let mut most = new(0xA0).unwrap();
    assert_eq!(most.battery_ram().len(), 0x1_0000);
    let state = state(&mut most);
    assert!(most.load_state(&state));
    for sizes in [0xB0, 0x0B, 0xF0, 0xAA] {
        assert!(new(sizes).is_none(), "{sizes:x}");
    }
}

/// With its CHR ROM off, the bus still holds the low half of the address: games with this
/// board check that they do not get their data.
#[test]
fn nothing_answers_in_place_of_a_protected_chr_rom() {
    let mut file = rom(185, 5, true);
    // The ROM lets every value through at 0x8000.
    file[16] = 0xFF;
    let mut console = Program::default()
        .write(0x8000, 2)
        .write(0x2006, 0x1F)
        .write(0x2006, 0xF3)
        .write(0x2007, 0x99)
        .write(0x2006, 0x1F)
        .write(0x2006, 0xF3)
        .read(0x2007, 0x20)
        .read(0x2007, 0x20)
        .read(0x2007, 0x21)
        .run(&file);
    assert_eq!(console.work_ram()[0x20..0x22], [0xF3, 0xF4]);
}

/// What a board shows depends on its registers and on nothing that was shown before:
/// otherwise a loaded state looks different from the one that was saved.
#[test]
fn boards_show_the_same_after_loading_an_early_state() {
    use crate::fuzz_tests::{console, new_list, Random};
    for &(mapper, submapper, chr_rom) in BOARDS {
        for wiring in [0, 1, 8] {
            let mut file = rom(mapper, submapper, chr_rom);
            file[6] |= wiring;
            let mut console = console(&file);
            let early = state(&mut console);
            let banks = console.bus.banks;
            let mut random = Random(mapper.into());
            for _ in 0..3 {
                new_list(&mut [&mut console], &mut random);
                console.run_frame(false);
            }
            assert!(console.load_state(&early));
            let name = format!("mapper {mapper}.{submapper}, wiring {wiring}");
            assert!(console.bus.banks.prg == banks.prg, "{name}: PRG");
            assert!(console.bus.banks.chr == banks.chr, "{name}: CHR");
            assert_eq!(console.bus.banks.nametables, banks.nametables, "{name}");
            assert!(console.bus.banks == banks, "{name}");
        }
    }
}

/// Nobody sees the tiles of the line before the picture, but the PPU fetches them.
#[test]
fn the_mmc5s_split_screen_begins_with_the_picture() {
    let mut console = Program::default()
        .write(0x5200, 0xC0)
        .write(0x5201, 8)
        .write(0x2001, 0x18)
        .run(&rom(5, 0, true));
    console.run_frame(true);
}

#[test]
fn an_eeprom_without_a_command_ignores_its_clock() {
    let program = [
        0xA9, 0x20, 0x8D, 0x0D, 0x80, 0xA9, 0x00, 0x8D, 0x0D, 0x80, 0x4C, 0x00, 0x03,
    ];
    with(&rom(16, 5, true), &program).run_frame(true);
}

/// Boards count in one go what passed since they were last looked at.
#[test]
fn boards_count_many_cycles_like_single_ones() {
    use crate::boards::{board, Timer};
    use crate::fuzz_tests::Random;
    for &(mapper, submapper, chr_rom) in BOARDS {
        let file = rom(mapper, submapper, chr_rom);
        let new = || board(&Cartridge::parse(&file, None).unwrap()).unwrap();
        let mut random = Random(mapper.into());
        for round in 0..200 {
            let (mut one, mut many) = (new(), new());
            for _ in 0..60 {
                let address = 0x8000 | (random.next() >> 5) as u16 & 0x700F;
                // Small numbers, so that the counters get somewhere.
                let value = (random.next() >> 6) as u8 & [0xFF, 0x0F, 0x03][round % 3];
                one.write(address, value, false);
                many.write(address, value, false);
            }
            if one.timer() != Timer::Cycles {
                continue;
            }
            let name = format!("mapper {mapper}.{submapper}, round {round}");
            let mut left = 3000;
            while left > 0 && !many.irq() {
                let foretold = many.steps_to_irq();
                let steps = (random.next() >> 7) % 97 + 1;
                for step in 1..=steps {
                    let before = one.irq();
                    one.count(1);
                    if one.irq() && !before {
                        assert_eq!(foretold, Some(step), "{name}");
                    }
                }
                many.count(steps);
                assert_eq!(one.irq(), many.irq(), "{name}, {steps} steps");
                assert!(one.irq() || foretold.is_none_or(|at| at > steps), "{name}");
                assert_eq!(one.steps_to_irq(), many.steps_to_irq(), "{name}");
                left -= steps as i32;
            }
        }
    }
}

/// nesdev.org, "INES Mapper 018": the interrupt comes when the counter wraps.
#[test]
fn the_ss88006_interrupts_when_it_wraps() {
    let file = rom(18, 0, true);
    let mut board = crate::boards::board(&Cartridge::parse(&file, None).unwrap()).unwrap();
    for (start, steps) in [(0, 1), (5, 6)] {
        // Four bits that count.
        board.write(0xE000, start, false);
        board.write(0xF000, 0, false);
        board.write(0xF001, 9, false);
        assert_eq!(board.steps_to_irq(), Some(steps));
        board.count(steps - 1);
        assert!(!board.irq());
        board.count(1);
        assert!(board.irq());
    }
}

/// Writes to sprite memory while the PPU uses it only move the address on.
#[test]
fn sprite_memory_cannot_be_written_during_the_picture() {
    use nostyra_cpu_6502::Bus as _;
    let mut console = Program::default().run(&rom(0, 0, true));
    let bus = &mut console.bus;
    let at = |bus: &crate::console::Bus, line, dot| {
        bus.clocks.clock(bus.ppu.pre_render + line * 341 + dot)
    };
    bus.ppu.oam.fill(0x55);
    bus.write(0x2003, 0x11, 5);
    bus.write(0x2004, 1, 8);
    assert_eq!((bus.ppu.oam[0x11], bus.ppu.oam_address), (1, 0x12));
    // With rendering off, lines do not matter.
    bus.write(0x2004, 2, at(bus, 3, 100));
    assert_eq!((bus.ppu.oam[0x12], bus.ppu.oam_address), (2, 0x13));
    bus.write(0x2001, 0x18, at(bus, 4, 100));
    bus.write(0x2004, 3, at(bus, 4, 200));
    assert_eq!((bus.ppu.oam[0x13], bus.ppu.oam_address), (0x55, 0x17));
    // It is set to 0 while the PPU fetches sprites.
    bus.write(0x2004, 4, at(bus, 5, 10));
    assert_eq!((bus.ppu.oam[0], bus.ppu.oam_address), (0x55, 4));
    bus.write(0x2003, 0x20, at(bus, 6, 290));
    bus.write(0x2004, 5, at(bus, 7, 10));
    assert_eq!((bus.ppu.oam[0x20], bus.ppu.oam_address), (0x55, 4));
    // The same for a whole page, but what comes before the picture still arrives.
    bus.ppu.oam.fill(0x55);
    bus.write(0x4014, 3, at(bus, 20, 10));
    assert_eq!(bus.ppu.oam, [0x55; 256]);
    let mut console = Program::default().write(0x2001, 0x18).run(&rom(0, 0, true));
    let bus = &mut console.bus;
    bus.ppu.oam.fill(0x55);
    bus.write(0x4014, 7, at(bus, -2, 0));
    let arrived = bus.ppu.oam.iter().position(|byte| *byte == 0x55);
    assert!((100..120).contains(&arrived.unwrap()), "{arrived:?}");
}

/// The two PPUs with PAL video have the emphasis bits for red and green the other way round.
#[test]
fn pal_swaps_red_and_green_emphasis() {
    let color = |region: u8, mask: u8| {
        let mut file = rom(0, 0, true);
        file[12] = region;
        let mut console = Program::default().write(0x2001, mask).run(&file);
        console.run_frame(true);
        console.pixels()[0]
    };
    for region in [1, 3] {
        assert_eq!(color(region, 0x20), color(0, 0x40));
        assert_eq!(color(region, 0x40), color(0, 0x20));
        assert_eq!(color(region, 0x80), color(0, 0x80));
    }
    assert_ne!(color(0, 0x20), color(0, 0x40));
}

/// nesdev.org, "INES Mapper 082": each part of the X1-017's RAM has a key, and reads as 0
/// without it.
#[test]
fn the_x1_017_locks_its_ram() {
    let mut console = Program::default()
        .write(0x6000, 0x11)
        .write(0x7EF7, 0xCA)
        .write(0x7EF9, 0x84)
        .write(0x6001, 0x22)
        .write(0x6801, 0x33)
        .write(0x73FF, 0x44)
        .read(0x6001, 0x20)
        .read(0x73FF, 0x21)
        .write(0x7EF7, 0xCB)
        .read(0x6001, 0x22)
        .run(&rom(82, 0, true));
    assert_eq!(console.battery_ram().len(), 0x1400);
    assert_eq!(console.battery_ram()[..2], [0, 0x22]);
    assert_eq!(console.battery_ram()[0x801], 0);
    assert_eq!(console.battery_ram()[0x13FF], 0x44);
    assert_eq!(console.work_ram()[0x20..0x23], [0x22, 0x44, 0]);
}

#[test]
fn a_stopped_cpu_does_not_answer_interrupts() {
    use crate::fuzz_tests::NMI_HANDLER;
    // Allows the NMI, then stops.
    let mut console = with(&rom(0, 0, true), &[0xA9, 0x80, 0x8D, 0x00, 0x20, 0x02]);
    for _ in 0..2 {
        console.run_frame(true);
    }
    let state = state(&mut console);
    assert!(console.load_state(&state));
    console.run_frame(true);
    assert_eq!(console.cpu.pc, 0x305);
    console.reset();
    // The handler of the NMI, and what the program does until it comes.
    for at in [0x305, NMI_HANDLER.into()] {
        console.work_ram()[at..at + 3].copy_from_slice(&[0x4C, at as u8, 0x03]);
    }
    console.run_frame(true);
    assert_eq!(console.cpu.pc, NMI_HANDLER);
}

type Block = (u32, usize, *const u8);

fn memory_map(console: &mut Console) -> Vec<Block> {
    let mut blocks = Vec::new();
    console.memory_map(&mut |start, ram| blocks.push((start, ram.len(), ram.as_ptr())));
    blocks
}

/// Achievements read cartridge RAM at 0x6000, also of games that do not save.
#[test]
fn the_memory_map_has_cartridge_ram_with_and_without_a_battery() {
    for (flag, battery) in [(0, 0), (2, 0x2000)] {
        let mut file = old_header(rom(0, 0, true));
        file[6] = file[6] & !2 | flag;
        let mut console = Program::default()
            .write(0x0012, 0x34)
            .write(0x6001, 0x5A)
            .write(0x7FFF, 0xA5)
            .run(&file);
        assert_eq!(console.battery_ram().len(), battery);
        let mut found = Vec::new();
        console.memory_map(&mut |start, ram| match start {
            0 => found.extend([ram[0x12]]),
            _ => found.extend([ram[1], ram[0x1FFF]]),
        });
        assert_eq!(found, [0x34, 0x5A, 0xA5]);
        let places: Vec<_> = memory_map(&mut console)
            .into_iter()
            .map(|(start, size, _)| (start, size))
            .collect();
        assert_eq!(places, [(0, 0x800), (0x6000, 0x2000)]);
    }
    // The MMC6 has its RAM elsewhere.
    let mut console = load(&mmc6(), None);
    let sizes: Vec<_> = memory_map(&mut console).iter().map(|b| b.1).collect();
    assert_eq!(sizes, [0x800, 0]);
}

#[test]
fn mapped_memory_does_not_move() {
    let mut console = load(&old_header(rom(5, 0, true)), None);
    let blocks = memory_map(&mut console);
    console.run_frame(true);
    let saved = state(&mut console);
    console.reset();
    assert!(memory_map(&mut console) == blocks, "after a reset");
    console.run_frame(true);
    assert!(console.load_state(&saved));
    assert!(memory_map(&mut console) == blocks, "after loading a state");
}
