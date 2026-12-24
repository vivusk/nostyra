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

#[test]
fn a_stopped_cpu_does_not_answer_interrupts() {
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
    for at in [0x305, 0x334] {
        console.work_ram()[at..at + 3].copy_from_slice(&[0x4C, at as u8, 0x03]);
    }
    console.run_frame(true);
    assert_eq!(console.cpu.pc, 0x334);
}
