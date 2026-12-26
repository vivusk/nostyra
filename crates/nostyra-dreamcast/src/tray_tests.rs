//! Two discs that the tests make themselves, in a drive that is opened and closed.

use std::path::Path;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use super::*;
use crate::disc::Discs;
use crate::disc_kit::{write_disc, Folder};

const READ: u32 = 16;
const CONTENTS: u32 = 18;
const PLAY_TRACKS: u32 = 20;
const INIT: u32 = 24;
const STREAM: u32 = 28;
const STATUS: u32 = 36;
const TARGET: u32 = 0x8C10_0000;
/// Half a second and a bit more, in pictures.
const A_WHILE: u32 = 32;

fn console(name: &str) -> (Console, Folder) {
    let folder = Folder::new(name);
    for number in [1, 2] {
        write_disc(&folder.0, number);
    }
    let list = folder.0.join("discs.m3u");
    std::fs::write(&list, "disc1.cue\ndisc2.cue\n").expect("list");
    let program = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-assets/roms/nostyra-test-dc-load.elf"
    );
    let mut console = Console::open(Path::new(program)).expect("program");
    console.bus.drive.discs = Discs::open(&list).expect("discs");
    (console, folder)
}

fn run(console: &mut Console, pictures: u32) {
    let outputs = Outputs {
        video: false,
        audio: false,
    };
    (0..pictures).for_each(|_| console.step(&Input::NONE, outputs));
}

/// How it went, and why it did not.
fn command(console: &mut Console, command: u32, parameters: [u32; 4]) -> (u32, u32) {
    console.bus.stop_drive();
    assert_ne!(console.bus.request_drive(command, parameters), 0);
    console.bus.serve_drive();
    while console.bus.drive.progress == progress::RUNNING {
        run(console, 1);
    }
    (console.bus.drive.progress, console.bus.drive.results[0])
}

/// Reads the head of the disc. Its byte 0x80 is another one on each.
fn read(console: &mut Console) -> (u32, u32) {
    command(console, READ, [150, 1, TARGET, 0])
}

fn number(console: &mut Console) -> u8 {
    let mut byte = [0];
    console.memory.parts().read(TARGET + 0x80, &mut byte);
    byte[0]
}

const GOOD: (u32, u32) = (progress::DONE, 0);

#[test]
fn a_program_notices_that_there_is_another_disc() {
    let (mut console, _folder) = console("tray");
    assert_eq!((read(&mut console), number(&mut console)), (GOOD, 1));
    assert!(!console.select(1), "the drive is closed");
    // All in one moment, as frontends do it.
    console.set_open(true);
    assert!(console.is_open());
    assert!(!console.select(2), "there are only two");
    assert!(console.select(1));
    console.set_open(false);
    assert!(!console.is_open());
    assert_eq!((console.index(), console.count()), (1, 2));
    // The program sees it open for a while.
    assert_eq!(console.bus.drive_status(), 6);
    assert_eq!(read(&mut console), (progress::FAILED, trouble::NO_DISC));
    run(&mut console, A_WHILE);
    assert_eq!(console.bus.drive_status(), 2);
    // Then the first command fails, but one that only asks for the drive does not count.
    assert_eq!(command(&mut console, STATUS, [0; 4]), GOOD);
    assert_eq!(
        command(&mut console, INIT, [0; 4]),
        (progress::FAILED, trouble::WAS_OPEN)
    );
    assert_eq!((read(&mut console), number(&mut console)), (GOOD, 2));
}

#[test]
fn an_open_drive_is_silent_and_stays_open() {
    let (mut console, _folder) = console("silent");
    assert_eq!(command(&mut console, PLAY_TRACKS, [2, 3, 15, 0]), GOOD);
    assert_eq!(console.bus.drive_status(), 3);
    console.set_open(true);
    assert_eq!(console.bus.due[Event::Music as usize], NEVER);
    // Closed, and opened again before it is really closed.
    console.set_open(false);
    console.set_open(true);
    run(&mut console, A_WHILE);
    assert_eq!(console.bus.drive_status(), 6);
    assert!(console.is_open());
    // Off and on again: nobody waits in front of an open drive.
    console.reset();
    assert!(!console.is_open());
    assert_eq!(read(&mut console), GOOD);
}

#[test]
fn a_state_knows_its_disc() {
    let (mut console, _folder) = console("state");
    let mut first = vec![0; console.state_size()];
    assert!(console.save_state(&mut first));
    console.set_open(true);
    console.select(1);
    console.set_open(false);
    let mut second = first.clone();
    assert!(console.save_state(&mut second));
    assert!(console.load_state(&first));
    assert_eq!((console.index(), console.bus.drive_status()), (0, 2));
    // The drive goes on closing.
    assert!(console.load_state(&second));
    assert_eq!((console.index(), console.bus.drive_status()), (1, 6));
    run(&mut console, A_WHILE);
    assert_eq!(console.bus.drive_status(), 2);
    console.bus.drive.discs.list.truncate(1);
    console.bus.drive.discs.current = 0;
    assert!(!console.load_state(&second), "that disc is not here");
    assert!(console.load_state(&first));
}

fn end(console: &mut Console) {
    run(console, 3);
    console.cpu.pc = 0x8C00_10E0;
    console.cpu.r[4] = 1;
}

fn is_in_menu(console: &Console) -> bool {
    console.cpu.pc & 0x1FFF_FFFF == 0x0C00_10E0
}

fn change_to(console: &mut Console, index: usize) {
    console.set_open(true);
    assert!(console.select(index));
    console.set_open(false);
}

#[test]
fn a_program_that_ends_starts_again() {
    let (mut console, _folder) = console("end");
    end(&mut console);
    run(&mut console, 1);
    assert!(console.clock < CLOCK / 50, "the clock begins again");
    // It waits for a disc.
    console.set_open(true);
    end(&mut console);
    run(&mut console, 5);
    assert_eq!(console.cpu.pc & 0xFFF, 0xE0);
    console.set_open(false);
    run(&mut console, A_WHILE);
    assert_ne!(console.cpu.pc & 0xFFF, 0xE0);
}

/// A machine without events never ends a picture. So this runs where the test can leave it.
fn soon(work: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let limit = std::time::Duration::from_secs(40);
    assert!(wait.recv_timeout(limit).is_ok(), "it failed, or never ends");
}

#[test]
fn the_menu_waits_after_a_disc_that_cannot_be_started() {
    soon(|| {
        let folder = Folder::new("menu");
        let good = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test-assets/roms/nostyra-test-dc.gdi"
        );
        let mut console = Console::open(Path::new(good)).expect("disc");
        let bad = Discs::open(&write_disc(&folder.0, 2)).expect("disc");
        console.bus.drive.discs.list.extend(bad.list);
        run(&mut console, 5);
        assert!(!is_in_menu(&console));
        // The program goes on with the other disc in the drive, until it ends.
        change_to(&mut console, 1);
        run(&mut console, A_WHILE);
        assert!(!is_in_menu(&console));
        end(&mut console);
        run(&mut console, 1);
        assert!(console.message().is_some());
        // It says so once, and pictures go on.
        run(&mut console, 10);
        assert!(is_in_menu(&console));
        assert_eq!(console.message(), None);
        let clock = console.clock;
        assert!(clock > CLOCK / 10);
        // So does a machine that is loaded there.
        let mut state = vec![0; console.state_size()];
        assert!(console.save_state(&mut state));
        console.bus.drive.is_refused = false;
        console.bus.drive.is_refused = false;
        assert!(console.load_state(&state));
        run(&mut console, 10);
        assert!(console.clock > clock);
        assert_eq!(console.message(), None);
        // The user may turn it off and on, which tries again.
        console.reset();
        run(&mut console, 10);
        assert!(console.message().is_some());
        // The same disc once more, and then the good one.
        change_to(&mut console, 1);
        run(&mut console, A_WHILE);
        assert!(console.message().is_some());
        change_to(&mut console, 0);
        run(&mut console, A_WHILE);
        assert_eq!(console.message(), None);
        assert!(!is_in_menu(&console));
    });
}

#[test]
fn a_stream_ends_when_the_drive_is_opened() {
    let (mut console, _folder) = console("stream");
    let take = |console: &mut Console| {
        let Console { memory, bus, .. } = console;
        bus.take_stream(memory.parts(), TARGET, 2048)
    };
    let begin = |console: &mut Console| {
        let (progress, _) = command(console, STREAM, [150, 4, 0, 0]);
        assert_eq!(progress, progress::STREAMING);
    };
    begin(&mut console);
    assert!(take(&mut console));
    assert_eq!(number(&mut console), 1);
    change_to(&mut console, 1);
    let drive = &console.bus.drive;
    assert_eq!(
        (drive.progress, drive.results[0]),
        (progress::FAILED, trouble::NO_DISC)
    );
    run(&mut console, A_WHILE);
    assert!(!take(&mut console));
    assert_eq!(number(&mut console), 1);
    // A new one after the program has noticed.
    read(&mut console);
    begin(&mut console);
    assert!(take(&mut console));
    assert_eq!(number(&mut console), 2);
}

#[test]
fn a_state_knows_that_the_drive_was_open() {
    let (mut console, _folder) = console("was-open");
    change_to(&mut console, 1);
    run(&mut console, A_WHILE);
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    let was_open = (progress::FAILED, trouble::WAS_OPEN);
    assert_eq!(read(&mut console), was_open);
    assert_eq!(read(&mut console), GOOD);
    assert!(console.load_state(&state));
    assert_eq!(read(&mut console), was_open);
}

/// Only builds that check sums would stop.
#[test]
fn answers_may_go_to_the_end_of_all_addresses() {
    let (mut console, _folder) = console("answers");
    for target in [u32::MAX - 9, u32::MAX - 3, u32::MAX] {
        assert_eq!(command(&mut console, CONTENTS, [0, target, 0, 0]), GOOD);
    }
}
