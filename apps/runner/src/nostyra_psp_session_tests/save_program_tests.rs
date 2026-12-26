//! `nostyra-test-psp.elf` with another task for `sceUtilitySavedata` at its start: to save 16
//! bytes of ours, or to load what a save has.

use crate::runner_real_core_suite::repo;

/// Where the program's save is, below the game's save folder.
pub(crate) const SAVE: &str = "PSP/SAVEDATA/NSTY00001DATA00";
/// What the program saves by itself. Its parameters follow in memory.
const OWN_BYTES: &[u8; 16] = b"NOSTYRA TEST SAV";
/// In the parameters: what to do.
const MODE: usize = 48;
const AUTOLOAD: u32 = 0;
const AUTOSAVE: u32 = 1;

fn test_program() -> (Vec<u8>, usize) {
    let program = std::fs::read(repo("test-assets/roms/nostyra-test-psp.elf")).unwrap();
    let mut places = program.windows(16).enumerate();
    let place = places.find(|(_, bytes)| bytes == OWN_BYTES).unwrap().0;
    let mode = place + 16 + MODE;
    assert_eq!(program[mode..mode + 4], AUTOSAVE.to_le_bytes());
    (program, place)
}

fn program(mode: u32, bytes: &[u8; 16]) -> Vec<u8> {
    let (mut program, place) = test_program();
    program[place..place + 16].copy_from_slice(bytes);
    let at = place + 16 + MODE;
    program[at..at + 4].copy_from_slice(&mode.to_le_bytes());
    program
}

pub(crate) fn saving_program(bytes: &[u8; 16]) -> Vec<u8> {
    program(AUTOSAVE, bytes)
}

/// Its 16 bytes are 0 until it has loaded the save.
pub(crate) fn loading_program() -> Vec<u8> {
    program(AUTOLOAD, &[0; 16])
}

/// The program's 16 bytes in main memory.
pub(crate) fn bytes_of(ram: &[u8]) -> [u8; 16] {
    let (program, place) = test_program();
    let word = |at: usize| u32::from_le_bytes(program[at..at + 4].try_into().unwrap()) as usize;
    // The only segment: from 0x100 in the file to its address.
    let (offset, address) = (word(0x34 + 4), word(0x34 + 8));
    let at = address - 0x0800_0000 + place - offset;
    ram[at..at + 16].try_into().unwrap()
}
