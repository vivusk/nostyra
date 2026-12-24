//! What the hardware does in corners that games reach and the random programs may miss.

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::fuzz_tests::rom;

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
