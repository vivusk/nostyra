//! Orders of programs that ask for more than there is, or for what they may not do.

use super::fs::NOT_THERE;
use super::ios::{Call, Open, Span};
use super::nand::{Rights, READS, WRITES};
use super::Wii;
use crate::console::Console;
use crate::disc::Disc;
use crate::model::Model;

const AT: u32 = 0x1_0000;
/// The drive's answers.
const DONE: i32 = 1;
const TROUBLE: i32 = 2;
const WRONG: i32 = 0x80;
const FORBIDDEN: i32 = -102;

/// The disc's name is asked for, into this stretch.
fn ask_name(console: &mut Console, wii: &mut Wii, to: Span) -> i32 {
    let call = Call {
        number: 0x70,
        given: Vec::new(),
        wanted: vec![to],
    };
    wii.ios.drive(console, &call).0
}

#[test]
fn the_drive_writes_only_where_memory_is() {
    let path = std::env::temp_dir().join(format!("nostyra-wii-order-{}.iso", std::process::id()));
    let picture: Vec<u8> = (0..0x8000u32).map(|i| i as u8 | 1).collect();
    std::fs::write(&path, &picture).expect("a file");
    let mut console = Console::of(Model::Wii);
    console.disc = Disc::open(&path).ok();
    assert!(console.disc.is_some());
    let mut wii = Wii::default();
    let mut ask = |at, bytes| ask_name(&mut console, &mut wii, Span { at, bytes });
    assert_eq!(ask(AT, 0x20), DONE);
    // Nowhere, over the end of a memory, and more than there is anywhere.
    assert_eq!(ask(0x0F00_0000, 0x20), WRONG);
    assert_eq!(ask(0x017F_FFF0, 0x20), WRONG);
    assert_eq!(ask(u32::MAX, u32::MAX), WRONG);
    // Only as much as there is room for.
    assert_eq!(ask(AT + 0x100, 4), DONE);
    let span = |at, bytes| Span { at, bytes };
    assert_eq!(console.bytes(span(AT, 0x20)), picture[..0x20]);
    let short = console.bytes(span(AT + 0x100, 8));
    assert_eq!(short, [&picture[..4], &[0; 4][..]].concat());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reading_a_partition_checks_the_memory_first() {
    let mut console = Console::of(Model::Wii);
    let mut wii = Wii::default();
    let order = [0x7100_0000u32, u32::MAX, 0].map(u32::to_be_bytes).concat();
    let given = Span { at: AT, bytes: 0xC };
    console.give(given, &order);
    let call = Call {
        number: 0x71,
        given: vec![given],
        wanted: vec![Span {
            at: 0x1000_0000,
            bytes: u32::MAX,
        }],
    };
    // Without a partition there is nothing to read.
    assert_eq!(wii.ios.drive(&mut console, &call).0, TROUBLE);
    assert!(console.room(call.wanted(0), u32::MAX).is_none());
}

#[test]
fn files_do_only_what_they_were_opened_for() {
    let mut console = Console::of(Model::Wii);
    let mut wii = Wii::default();
    let made = wii.ios.nand.put("/save", Rights::ALL, &[1, 2, 3, 4]);
    assert!(made.is_ok());
    let open = |path: &str, mode| Open::File {
        path: path.into(),
        position: 0,
        mode,
    };
    let from = Span { at: AT, bytes: 4 };
    console.give(from, &[9; 4]);
    let mut reads = open("/save", READS);
    assert_eq!(wii.ios.write(&mut console, &mut reads, from), FORBIDDEN);
    assert_eq!(wii.ios.nand.file("/save"), Some(&[1, 2, 3, 4][..]));
    let mut writes = open("/save", WRITES);
    assert_eq!(wii.ios.read(&mut console, &mut writes, from), FORBIDDEN);
    assert_eq!(wii.ios.write(&mut console, &mut writes, from), 4);
    assert_eq!(wii.ios.nand.file("/save"), Some(&[9; 4][..]));
    let mut gone = open("/gone", READS | WRITES);
    assert_eq!(wii.ios.read(&mut console, &mut gone, from), NOT_THERE);
}
