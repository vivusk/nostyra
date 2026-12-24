//! Programs that write anything anywhere, on every board: what the console's shortcuts leave
//! out must not show.

use crate::boards::board;
use crate::cartridge::Cartridge;
use crate::console::Console;
use nostyra_core_kit::SavedState;

/// Mappers with their submappers, and whether they have CHR ROM.
pub const BOARDS: &[(u16, u8, bool)] = &[
    (0, 0, true),
    (1, 0, true),
    (1, 0, false),
    (2, 0, false),
    (3, 0, true),
    (4, 0, true),
    (4, 1, true),
    (5, 0, true),
    (7, 0, false),
    (9, 0, true),
    (10, 0, true),
    (11, 0, true),
    (13, 0, false),
    (16, 4, true),
    (16, 5, true),
    (18, 0, true),
    (19, 0, true),
    (21, 1, true),
    (22, 0, true),
    (23, 2, true),
    (24, 0, true),
    (25, 1, true),
    (26, 0, true),
    (32, 0, true),
    (33, 0, true),
    (34, 0, false),
    (34, 1, true),
    (37, 0, true),
    (38, 0, true),
    (44, 0, true),
    (47, 0, true),
    (48, 0, true),
    (58, 0, true),
    (64, 0, true),
    (65, 0, true),
    (66, 0, true),
    (67, 0, true),
    (68, 0, true),
    (69, 0, true),
    (70, 0, true),
    (71, 0, false),
    (72, 0, true),
    (73, 0, false),
    (74, 0, true),
    (75, 0, true),
    (76, 0, true),
    (78, 1, true),
    (78, 3, true),
    (79, 0, true),
    (80, 0, true),
    (82, 0, true),
    (85, 0, true),
    (86, 0, true),
    (87, 0, true),
    (88, 0, true),
    (89, 0, true),
    (92, 0, true),
    (93, 0, false),
    (94, 0, false),
    (95, 0, true),
    (97, 0, true),
    (101, 0, true),
    (113, 0, true),
    (118, 0, true),
    (119, 0, true),
    (140, 0, true),
    (144, 0, true),
    (146, 0, true),
    (151, 0, true),
    (152, 0, true),
    (153, 0, false),
    (154, 0, true),
    (155, 0, true),
    (158, 0, true),
    (159, 0, true),
    (180, 0, false),
    (184, 0, true),
    (185, 0, true),
    (191, 0, true),
    (192, 0, true),
    (194, 0, true),
    (200, 0, true),
    (202, 0, true),
    (203, 0, true),
    (206, 0, true),
    (207, 0, true),
    (210, 1, true),
    (210, 2, true),
    (225, 0, true),
    (226, 0, false),
    (227, 0, false),
    (232, 0, false),
    (240, 0, true),
    (241, 0, false),
    (245, 0, false),
    (255, 0, true),
];

/// Repeats the writes in a list at 0x400: a page of them for each half of a frame or so.
/// Changes memory in between, waits for the PPU, and adds up what it reads.
const PROGRAM: &[u8] = &[
    0x58, // 0x300: cli
    0xA2, 0x00, // ldx #0
    0xBD, 0x00, 0x04, // 0x303: lda 0x400,x
    0x85, 0x00, // sta 0
    0xBD, 0x00, 0x05, // lda 0x500,x
    0x85, 0x01, // sta 1
    0xBD, 0x00, 0x06, // lda 0x600,x
    0xA0, 0x00, // ldy #0
    0xFE, 0x00, 0x60, // inc 0x6000,x
    0x91, 0x00, // sta (0),y
    0xF3, 0x04, // 0x317: isc (4),y or another one of `CHANGES`
    0x4D, 0x02, 0x20, // eor 0x2002
    0x4D, 0x15, 0x40, // eor 0x4015
    0x6D, 0x16, 0x40, // adc 0x4016
    0x51, 0x02, // eor (2),y
    0x45, 0x10, // eor 0x10
    0x85, 0x10, // sta 0x10
    0xBC, 0x00, 0x07, // ldy 0x700,x
    0x88, // 0x32B: dey
    0xD0, 0xFD, // bne 0x32B
    0xE8, // inx
    0xD0, 0xD2, // bne 0x303
    0x2C, 0x02, 0x20, // 0x331: bit 0x2002
    0x10, 0xFB, // bpl 0x331
    0x4C, 0x00, 0x03, // jmp 0x300
];

/// Instructions that read and write twice, and one that only reads.
const CHANGES: [u8; 4] = [
    0xF3, // isc (n),y
    0xD3, // dcp (n),y
    0x13, // slo (n),y
    0xB1, // lda (n),y
];
const CHANGE_AT: usize = 0x317;

/// Where the vectors of the test ROMs point.
pub const NMI_HANDLER: u16 = 0x3F0;
pub const IRQ_HANDLER: u16 = 0x3F3;
const HANDLERS: &[u8] = &[
    0xE6, 0x11, // 0x3F0, NMI: inc 0x11
    0x40, // rti
    0xE6, 0x12, // 0x3F3, IRQ: inc 0x12
    0x68, // pla
    0x09, 0x04, // ora #4
    0x48, // pha
    0x40, // rti
];

pub struct Random(pub u32);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x915F_77F5).wrapping_add(0x1234_5677);
        self.0 ^ self.0 >> 15
    }
}

pub fn rom(mapper: u16, submapper: u8, chr_rom: bool) -> Vec<u8> {
    let (prg, chr) = (0x4_0000, if chr_rom { 0x2_0000 } else { 0 });
    let mut file = b"NES\x1A".to_vec();
    file.extend([(prg >> 14) as u8, (chr >> 13) as u8]);
    file.extend([(mapper as u8) << 4 | 2, mapper as u8 & 0xF0 | 8]);
    file.extend([submapper << 4 | (mapper >> 8) as u8, 0, 0x70]);
    file.extend([if chr_rom { 0 } else { 7 }, 0, 0, 0, 0]);
    let mut random = Random(1);
    let start = file.len();
    file.resize_with(start + prg + chr, || (random.next() >> 7) as u8);
    for page in file[start..start + prg].as_chunks_mut::<0x2000>().0 {
        let vectors = [NMI_HANDLER, 0x300, IRQ_HANDLER].map(u16::to_le_bytes);
        page[0x1FFA..].copy_from_slice(vectors.as_flattened());
    }
    file
}

pub fn console(file: &[u8]) -> Console {
    let mut console = Console::new(&Cartridge::parse(file, None).unwrap()).unwrap();
    console.work_ram()[0x300..][..PROGRAM.len()].copy_from_slice(PROGRAM);
    console.work_ram()[NMI_HANDLER.into()..][..HANDLERS.len()].copy_from_slice(HANDLERS);
    console
}

/// Somewhere that matters: mostly the PPU, the sound and the board.
fn address(random: &mut Random) -> u16 {
    let low = (random.next() >> 5) as u16;
    match random.next() >> 9 & 15 {
        0..=3 => 0x2000 | low & 7,
        4 => 0x2006 + (low & 1),
        5 => 0x4000 + low % 0x18,
        6 => 0x5000 | low & 0xFFF,
        7 => 0x6000 | low & 0x1FFF,
        8 => 0x7EF0 | low & 0xF,
        9..=11 => 0x8000 | low & 0x7003,
        _ => 0x8000 | low & 0x7FFF,
    }
}

pub fn new_list(console: &mut [&mut Console], random: &mut Random) {
    let read_from = address(random).to_le_bytes();
    let change_at = address(random).to_le_bytes();
    let change = CHANGES[random.next() as usize >> 7 & 3];
    for console in &mut *console {
        let ram = console.work_ram();
        ram[2..4].copy_from_slice(&read_from);
        ram[4..6].copy_from_slice(&change_at);
        ram[CHANGE_AT] = change;
    }
    for i in 0..0x100 {
        let address = address(random);
        let value = match address {
            // Mostly with the picture and interrupts on.
            0x2000 => random.next() >> 6 | 0x80,
            0x2001 if random.next() & 0x300 != 0 => random.next() >> 6 | 0x18,
            _ => random.next() >> 6,
        } as u8;
        // Never where the program is.
        let [low, high] = address.to_le_bytes();
        let wait = (random.next() >> 8) as u8 & 0x1F | 1;
        for console in &mut *console {
            let ram = console.work_ram();
            (ram[0x400 + i], ram[0x500 + i]) = (low, high);
            (ram[0x600 + i], ram[0x700 + i]) = (value, wait);
        }
    }
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// The same cartridge in another console, with other RAM, wiring or an old header.
fn vary(file: &mut [u8], random: &mut Random) {
    let mut one_of = |values: &[u8]| values[(random.next() >> 8) as usize % values.len()];
    file[6] = file[6] & !0x0B | one_of(&[0, 1, 8]) | one_of(&[0, 2]);
    if one_of(&[0, 0, 1]) != 0 {
        file[7] &= 0xF0;
        file[8..16].fill(0);
        return;
    }
    file[10] = one_of(&[0x00, 0x07, 0x70, 0x77, 0x05, 0x40, 0x90, 0x09]);
    if file[5] == 0 {
        file[11] = one_of(&[7, 7, 9, 0x70]);
    } else {
        file[11] = one_of(&[0, 0, 7]);
    }
    file[12] = one_of(&[0, 1, 3]);
}

/// Runs a test with a few random programs, or as many as `NES_FUZZ_SEEDS` says: some hundreds
/// before a release, with `--release`. The first has the plain header.
pub fn each_board(test: impl Fn(&str, &[u8], &mut Random) + Sync) {
    let seeds = std::env::var("NES_FUZZ_SEEDS").map_or(2, |seeds| seeds.parse().unwrap());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || loop {
        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(&(mapper, submapper, chr_rom)) = BOARDS.get(at) else {
            return;
        };
        for seed in 0..seeds {
            let name = format!("mapper {mapper}.{submapper}, seed {seed}");
            let mut random = Random((seed << 16) + u32::from(mapper) * 8 + u32::from(submapper));
            let mut file = rom(mapper, submapper, chr_rom);
            if seed > 0 {
                vary(&mut file, &mut random);
            }
            test(&name, &file, &mut random);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(work);
        }
    });
}

#[test]
fn all_boards_are_known() {
    for mapper in 0..=0xFFF {
        let file = rom(mapper, 0, true);
        let known = board(&Cartridge::parse(&file, None).unwrap()).is_some();
        let tested = BOARDS.iter().any(|board| board.0 == mapper);
        // The same as one of the list.
        let twin = matches!(mapper, 36 | 240 | 158 | 5 | 9);
        assert!(known == tested || twin, "mapper {mapper}: {known}");
    }
}

#[test]
fn skipped_frames_and_silence_change_nothing() {
    each_board(|name, file, random| {
        let (mut full, mut lazy) = (console(file), console(file));
        for frame in 0..16 {
            new_list(&mut [&mut full, &mut lazy], random);
            lazy.set_muted(random.next() & 0x80 != 0);
            full.run_frame(true);
            lazy.run_frame(random.next() & 0x100 != 0);
            full.audio().clear();
            lazy.audio().clear();
            assert!(
                state(&mut full) == state(&mut lazy),
                "{name}, frame {frame}"
            );
        }
    });
}

#[test]
fn whole_lines_look_like_single_dots() {
    each_board(|name, file, random| {
        let (mut fast, mut slow) = (console(file), console(file));
        slow.bus.ppu.only_dots = true;
        for frame in 0..16 {
            new_list(&mut [&mut fast, &mut slow], random);
            fast.run_frame(true);
            slow.run_frame(true);
            let differs = |(a, b): (&u32, &u32)| a != b;
            let first = fast.pixels().iter().zip(slow.pixels()).position(differs);
            let first = first.map(|at| (at / 256, at % 256));
            assert_eq!(first, None, "{name}, frame {frame}: line, column");
            assert!(
                state(&mut fast) == state(&mut slow),
                "{name}, frame {frame}"
            );
        }
    });
}

#[test]
fn a_loaded_state_goes_on_the_same() {
    each_board(|name, file, random| {
        let (mut first, mut second) = (console(file), console(file));
        for frame in 0..16 {
            new_list(&mut [&mut first, &mut second], random);
            first.run_frame(true);
            if frame % 4 == 0 {
                let saved = state(&mut first);
                assert!(second.load_state(&saved));
                let again = state(&mut second);
                let first = again.iter().zip(&saved).position(|(a, b)| a != b);
                let first = first.map(|at| saved.len() - at);
                assert_eq!(first, None, "{name}, frame {frame}: bytes from the end");
            } else {
                second.run_frame(true);
                assert!(first.pixels() == second.pixels(), "{name}, frame {frame}");
                assert!(
                    state(&mut first) == state(&mut second),
                    "{name}, frame {frame}"
                );
            }
        }
    });
}

#[test]
fn damaged_states_do_no_harm() {
    each_board(|_, file, random| {
        let mut console = console(file);
        console.run_frame(true);
        let good = state(&mut console);
        for _ in 0..16 {
            let mut bad = good.clone();
            for _ in 0..200 {
                // The chips are at the end, after the memory.
                let from = if random.next() & 0x40 != 0 {
                    bad.len() - 400
                } else {
                    16
                };
                let at = from + (random.next() >> 3) as usize % (bad.len() - from);
                bad[at] = (random.next() >> 7) as u8;
            }
            console.load_state(&bad);
            console.run_frame(true);
            console.run_frame(false);
            console.audio().clear();
        }
    });
}

/// A crashed game can end up in a BRK whose handler begins with a BRK.
#[test]
fn breaks_without_end_let_the_frames_go_on() {
    let mut console = console(&rom(0, 0, true));
    console.work_ram()[0x300] = 0;
    console.work_ram()[usize::from(IRQ_HANDLER)] = 0;
    for _ in 0..3 {
        console.run_frame(true);
    }
    assert_eq!(console.cpu.pc, IRQ_HANDLER);
}
