//! The drive and its discs, by way of its registers.

use nostyra_core_kit::SavedState;

use crate::cdrom::kind;
use crate::console::Console;
use crate::disc::Discs;
use crate::test_disc::{self, DATA, MIXED, SONG};
use crate::test_programs::{console_with_discs, for_each_seed, state, use_devices, Random};

const DRIVE: u32 = 0x1F80_1800;

pub(crate) struct Bench {
    pub console: Console,
}

impl Bench {
    /// A processor that runs in a circle, so that only the drive does something.
    pub fn new() -> Self {
        let mut console = console_with_discs(false);
        console.has_own_bios = false;
        console.poke32(0x8001_0000, 0x1000_FFFF);
        console.poke32(0x8001_0004, 0);
        console.cpu.pc = 0x8001_0000;
        console.schedule();
        Self { console }
    }

    fn write(&mut self, bank: u32, register: u32, value: u8) {
        let now = self.console.clock;
        self.console.write_io(DRIVE, bank, 1, now);
        self.console
            .write_io(DRIVE + register, value.into(), 1, now);
        self.console.write_io(DRIVE, 0, 1, now);
    }

    fn read(&mut self, register: u32) -> u8 {
        let now = self.console.clock;
        self.console.read_io(DRIVE + register, 1, now) as u8
    }

    /// The next interrupt and its bytes, once it was taken; `None` after two seconds.
    fn answer(&mut self) -> Option<(u8, Vec<u8>)> {
        let end = self.console.clock + 2 * 33_868_800;
        while self.console.clock < end {
            self.console.run_one_block();
            let now = self.console.clock;
            self.console.write_io(DRIVE, 1, 1, now);
            let raised = self.read(3) & 7;
            if raised == 0 {
                continue;
            }
            let mut bytes = Vec::new();
            while self.read(0) & 0x20 != 0 {
                bytes.push(self.read(1));
            }
            self.write(1, 3, 0x1F);
            return Some((raised, bytes));
        }
        None
    }

    pub fn command(&mut self, command: u8, parameters: &[u8]) -> (u8, Vec<u8>) {
        for &parameter in parameters {
            self.write(0, 2, parameter);
        }
        self.write(0, 1, command);
        self.answer().unwrap()
    }

    /// A command with two answers; the second one.
    fn long_command(&mut self, command: u8, parameters: &[u8]) -> (u8, Vec<u8>) {
        assert_eq!(self.command(command, parameters).0, kind::ACKNOWLEDGE);
        self.answer().unwrap()
    }

    pub fn go_to(&mut self, sector: u32) {
        let place = disc_image::cd_image::to_msf(sector + 150);
        assert_eq!(self.command(2, &place).0, kind::ACKNOWLEDGE);
    }

    /// Fetches the announced sector.
    fn data(&mut self, length: usize) -> Vec<u8> {
        self.write(0, 3, 0);
        self.write(0, 3, 0x80);
        (0..length).map(|_| self.read(2)).collect()
    }

    pub fn raw(&mut self, sector: u32) -> Vec<u8> {
        self.console.discs.sector(sector + 150).to_vec()
    }
}

#[test]
fn tracks_are_told() {
    let mut bench = Bench::new();
    assert_eq!(bench.command(1, &[]), (kind::ACKNOWLEDGE, vec![2]));
    assert_eq!(bench.command(0x13, &[]).1, [2, 1, 3]);
    // The second track starts at 00:05:30, the lead-out at 00:06:60.
    assert_eq!((DATA, SONG), (240, 60));
    assert_eq!(bench.command(0x14, &[2]).1, [2, 0, 5]);
    assert_eq!(bench.command(0x14, &[0]).1, [2, 0, 6]);
    assert_eq!(bench.command(0x14, &[4]), (kind::ERROR, vec![3, 0x10]));
    assert_eq!(bench.command(0x14, &[]), (kind::ERROR, vec![3, 0x20]));
    assert_eq!(bench.command(0x55, &[]), (kind::ERROR, vec![3, 0x40]));
    let (kind, id) = bench.long_command(0x1A, &[]);
    assert_eq!((kind, &id[..]), (2, &b"\x02\0\x20\0SCEA"[..]));
}

#[test]
fn sectors_arrive_in_order_and_whole() {
    let mut bench = Bench::new();
    bench.command(0xE, &[0]);
    bench.go_to(30);
    assert_eq!(bench.command(6, &[]).0, kind::ACKNOWLEDGE);
    for sector in 30..34 {
        assert_eq!(bench.answer().unwrap(), (kind::DATA, vec![0x22]));
        assert!(
            bench.data(0x800) == bench.raw(sector)[24..0x818],
            "{sector}"
        );
    }
    assert_eq!(bench.command(0x10, &[]).1, bench.raw(33)[12..20]);
    assert_eq!(bench.long_command(9, &[]), (kind::COMPLETE, vec![2]));

    // Twice as fast, and with headers.
    bench.command(0xE, &[0xA0]);
    bench.go_to(100);
    bench.command(6, &[]);
    bench.answer();
    let before = bench.console.clock;
    assert!(bench.data(0x924) == bench.raw(100)[12..]);
    bench.answer();
    let time = bench.console.clock - before;
    assert!((220_000..232_000).contains(&time), "{time}");
}

#[test]
fn sound_sectors_stay_away_from_the_program() {
    let mut bench = Bench::new();
    bench.command(0xE, &[0x40]);
    bench.go_to(MIXED);
    bench.command(6, &[]);
    for sector in [1, 2, 3, 5, 6] {
        assert_eq!(bench.answer().unwrap().0, kind::DATA);
        assert!(bench.data(0x800) == bench.raw(MIXED + sector)[24..0x818]);
    }
}

#[test]
fn songs_play_with_reports_and_end() {
    let mut bench = Bench::new();
    bench.command(0xE, &[6]);
    assert_eq!(bench.command(3, &[2]).0, kind::ACKNOWLEDGE);
    let mut reports = 0;
    let end = loop {
        let (kind, bytes) = bench.answer().unwrap();
        if kind != kind::DATA {
            break (kind, bytes);
        }
        assert_eq!((bytes[0], bytes[1], bytes.len()), (0x82, 2, 8));
        reports += 1;
    };
    // The song has 45 sectors, and the report comes every ten.
    assert_eq!((end, reports), ((kind::END, vec![2]), 5));
    assert_eq!(bench.command(0x11, &[]).1[..2], [2, 1]);

    // Songs cannot be read as data.
    bench.go_to(DATA + SONG);
    bench.command(6, &[]);
    assert_eq!(bench.answer().unwrap(), (kind::ERROR, vec![3, 0x40]));
}

#[test]
fn another_disc_comes_in_while_the_lid_is_open() {
    let mut bench = Bench::new();
    let first = bench.console.discs.id();
    bench.go_to(30);
    bench.command(6, &[]);
    bench.console.set_lid(true);
    assert_eq!(bench.answer().unwrap(), (kind::ERROR, vec![0x11, 8]));
    assert_eq!(bench.command(1, &[]).1, [0x10]);
    assert_eq!(bench.command(0x1A, &[]), (kind::ERROR, vec![0x11, 0x80]));
    assert!(bench.console.discs.select(1));
    assert_ne!(bench.console.discs.id(), first);
    bench.console.set_lid(false);
    // The flag stays until the program has seen it with the lid closed.
    assert_eq!(bench.command(1, &[]).1, [0x12]);
    assert_eq!(bench.command(1, &[]).1, [2]);
    // Looking up the tracks takes a while.
    assert_eq!(bench.command(0x13, &[]).0, kind::ERROR);
    for _ in 0..120 {
        bench.console.run_frame();
    }
    assert_eq!(bench.command(0x13, &[]).1, [2, 1, 3]);
}

#[test]
fn states_bring_their_disc_along() {
    let mut bench = Bench::new();
    bench.go_to(30);
    bench.command(6, &[]);
    bench.answer();
    let saved = state(&mut bench.console);
    let expected = bench.data(0x800);
    let after = state(&mut bench.console);

    let mut other = Bench::new();
    other.console.discs.select(1);
    assert!(other.console.load_state(&saved));
    assert_eq!(other.console.discs.index(), 0);
    assert!(other.data(0x800) == expected);
    assert!(state(&mut other.console) == after);

    // Without the disc there is a reason to show, and nothing changes.
    let mut empty = Console::new(false);
    empty.discs = Discs::default();
    let before = state(&mut empty);
    assert!(!empty.load_state(&saved));
    assert!(empty.message.take().unwrap().contains("another disc"));
    assert!(state(&mut empty) == before);
}

/// A whole sector without asking for each one anew: the request stays on.
#[test]
fn the_request_for_data_goes_on_with_the_next_sector() {
    let mut bench = Bench::new();
    bench.command(0xE, &[0x20]);
    bench.go_to(30);
    bench.command(6, &[]);
    for sector in 30..33 {
        assert_eq!(bench.answer().unwrap().0, kind::DATA);
        bench.write(0, 3, 0x80);
        let raw = bench.raw(sector);
        let mut data: Vec<u8> = (0..0x10).map(|_| bench.read(2)).collect();
        // In the middle of a sector the same request changes nothing.
        bench.write(0, 3, 0x80);
        assert_eq!(bench.read(0) & 0x40, 0x40);
        data.extend((0x10..0x924).map(|_| bench.read(2)));
        assert!(data == raw[12..], "{sector}");
        assert_eq!(bench.read(0) & 0x40, 0, "nothing is left");
    }
}

#[test]
fn an_empty_drive_says_so() {
    let mut bench = Bench::new();
    bench.console.discs = Discs::default();
    bench.console.cdrom = crate::cdrom::Cdrom::new(false);
    let (kind, bytes) = bench.long_command(0x1A, &[]);
    assert_eq!(
        (kind, &bytes[..]),
        (kind::ERROR, &[8, 0x40, 0, 0, 0, 0, 0, 0][..])
    );
}

#[test]
fn a_reset_empties_the_decoder() {
    let mut bench = Bench::new();
    let is_decoding = |bench: &mut Bench| bench.read(0) & 4 != 0;
    bench.console.spu.cd.push_compressed(1, &[0x11; 0x900]);
    // Only sound from the program would end here.
    bench.write(1, 3, 0x20);
    assert!(is_decoding(&mut bench));
    // An answer that nobody takes, a parameter, and a command that is not sent on yet.
    bench.write(0, 1, 1);
    while bench.console.cdrom.next() != u64::MAX {
        bench.console.run_one_block();
    }
    bench.write(0, 2, 5);
    bench.write(0, 1, 1);
    let state = bench.read(0);
    assert_eq!(state & 0xBC, 0xB4, "{state:x}");
    bench.write(1, 3, 0x80);
    let state = bench.read(0);
    assert_eq!(state & 0xFC, 0x18, "{state:x}");
    let now = bench.console.clock;
    bench.console.write_io(DRIVE, 1, 1, now);
    assert_eq!(bench.read(3) & 7, 0);
    bench.console.write_io(DRIVE, 0, 1, now);
    assert_eq!(bench.command(1, &[]).0, kind::ACKNOWLEDGE);
}

#[test]
fn a_session_that_is_not_there_stays_away() {
    let mut bench = Bench::new();
    assert_eq!(bench.long_command(0x12, &[1]), (kind::COMPLETE, vec![2]));
    assert_eq!(bench.command(0x12, &[2]).0, kind::ACKNOWLEDGE);
    // Another command in between has parameters of its own.
    assert_eq!(bench.command(0x14, &[1]).0, kind::ACKNOWLEDGE);
    assert_eq!(bench.answer().unwrap(), (kind::ERROR, vec![6, 0x40]));
}

/// A disc is the same disc as a sheet with songs, as its data track alone and as an image
/// without a sheet.
#[test]
fn a_disc_is_known_whatever_the_image_is_like() {
    let open = |name: &str| {
        crate::test_disc::with_discs(|path| Discs::open(&path.with_file_name(name)).unwrap())
    };
    let sheet = open("0.cue");
    let alone = open("alone.cue");
    let bare = open("bare.bin");
    assert_eq!(sheet.current().unwrap().image.tracks().len(), 3);
    assert_eq!(alone.current().unwrap().image.tracks().len(), 1);
    assert_eq!(sheet.id(), alone.id());
    assert_eq!(sheet.id(), bare.id());
    assert_ne!(sheet.id(), open("1.cue").id());

    let mut one = Bench::new();
    one.console.discs = open("0.cue");
    let saved = state(&mut one.console);
    one.console.discs = open("bare.bin");
    assert!(one.console.load_state(&saved));
}

/// Whatever is wrong with the files, the console goes on, and says what a state needs.
#[test]
fn damaged_discs_do_no_harm() {
    for_each_seed(|seed| {
        let mut random = Random(seed + 4000);
        for _ in 0..4 {
            let damage = |image: &mut Vec<u8>, sheet: &mut Vec<u8>| {
                // What the start reads lies at the beginning.
                for _ in 0..random.below(60) {
                    let sector = [16, 18, 19, 20, random.below(300)][random.below(5) as usize];
                    let place = (sector * 2352 + random.below(400)) as usize;
                    image[place] = [0, 0xFF, 0x80, random.next() as u8][random.below(4) as usize];
                }
                match random.below(6) {
                    0 => image.truncate(random.below(image.len() as u32) as usize),
                    1 => image.truncate(random.below(3) as usize),
                    2 | 3 => {
                        let place = random.below(sheet.len() as u32) as usize;
                        sheet[place] = b"0 9:\n\"A"[random.below(7) as usize];
                    }
                    _ => {}
                }
            };
            let open = |path: &std::path::Path| Console::open(path, &|_| None, false);
            let Ok(mut console) = test_disc::with_damage(damage, open) else {
                continue;
            };
            for frame in 0..40 {
                console.run_frame();
                if frame > 20 {
                    use_devices(&mut console, &mut random);
                }
            }
            let saved = state(&mut console);
            assert!(console.load_state(&saved), "seed {seed}");
            assert!(state(&mut console) == saved, "seed {seed}");
        }
    });
}
