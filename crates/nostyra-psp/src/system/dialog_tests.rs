//! Saved games, dialogs and files, with calls as a program makes them.

use super::savedata::{mode, result};
use super::table::hash_of;
use crate::console::Console;
use crate::cpu::reg;
use crate::sfo::Sfo;

const CROSS: u32 = 0x4000;
const CIRCLE: u32 = 0x2000;
const RIGHT: u32 = 0x20;
const DOWN: u32 = 0x40;

/// Where the parameters are, the data, the names of a list, and other texts.
const ASK: u32 = 0x0890_0000;
const DATA: u32 = 0x0891_0000;
const NAMES: u32 = 0x0892_0000;
const TEXT: u32 = 0x0893_0000;

fn call(c: &mut Console, name: &str, arguments: &[u32]) -> u32 {
    c.kernel.imports[0] = hash_of(name).expect("there is such a function");
    c.find_functions();
    c.cpu.r[reg::A0..reg::A0 + arguments.len()].copy_from_slice(arguments);
    c.call(0);
    c.cpu.r[reg::V0]
}

fn text(c: &mut Console, at: u32, text: &str) -> u32 {
    c.write_bytes(at, text.as_bytes());
    c.write_bytes(at + text.len() as u32, &[0]);
    at
}

/// Begins to save or load.
fn begin(c: &mut Console, mode: u32, save: &str, data: &[u8]) {
    c.fill(ASK, 0x600, 0);
    c.fill(DATA, 0x100, 0);
    c.write_word(ASK + 8, 1);
    c.write_word(ASK + 48, mode);
    text(c, ASK + 60, "TEST00001");
    text(c, ASK + 76, save);
    c.write_word(ASK + 96, NAMES);
    c.fill(NAMES, 20 * 4, 0);
    for i in 0..3 {
        text(c, NAMES + 20 * i, &format!("DATA{i}"));
    }
    text(c, ASK + 100, "DATA.BIN");
    c.write_word(ASK + 116, DATA);
    c.write_word(ASK + 120, 0x100);
    c.write_word(ASK + 124, data.len() as u32);
    c.write_bytes(DATA, data);
    text(c, ASK + 256, "A name");
    c.kernel.pad[0] = 0;
    assert_eq!(call(c, "sceUtilitySavedataInitStart", &[ASK]), 0);
    assert_eq!(call(c, "sceUtilitySavedataGetStatus", &[]), 1);
}

/// Pictures with these buttons. The state at the end.
fn press(c: &mut Console, buttons: &[u32]) -> u32 {
    let mut status = 2;
    for &buttons in buttons {
        for pad in [0, buttons, buttons, buttons] {
            c.kernel.pad[0] = pad;
            call(c, "sceUtilitySavedataUpdate", &[1]);
            status = call(c, "sceUtilitySavedataGetStatus", &[]);
        }
    }
    status
}

fn result(c: &Console) -> u32 {
    c.read_word(ASK + 28)
}

#[test]
fn a_game_is_saved_and_loaded_with_the_pad() {
    let mut c = super::idle_console();
    begin(&mut c, mode::LIST_SAVE, "", b"one");
    // The list is there after the first pictures. The second place is empty.
    assert_eq!(press(&mut c, &[0, DOWN]), 2);
    assert_eq!(press(&mut c, &[CROSS]), 3);
    assert_eq!((result(&c), c.read_text(ASK + 76, 20)), (0, "DATA1".into()));
    call(&mut c, "sceUtilitySavedataShutdownStart", &[]);
    let status = [0; 2].map(|_| call(&mut c, "sceUtilitySavedataGetStatus", &[]));
    assert_eq!(status, [4, 0]);

    // Nobody writes over it by pressing the same button all the time.
    begin(&mut c, mode::LIST_SAVE, "", b"two");
    assert_eq!(press(&mut c, &[0, DOWN, CROSS, CROSS, CIRCLE]), 3);
    assert_eq!(result(&c), result::CANCELLED);
    begin(&mut c, mode::LIST_LOAD, "", b"");
    assert_eq!(press(&mut c, &[0, CROSS]), 3);
    assert_eq!((result(&c), c.read_word(ASK + 124)), (0, 3));
    assert_eq!(c.read_text(DATA, 9), "one");
    assert_eq!(c.read_text(ASK + 256, 128), "A name");

    begin(&mut c, mode::SAVE, "DATA1", b"three");
    assert_eq!(press(&mut c, &[0, RIGHT, CROSS]), 3);
    begin(&mut c, mode::AUTOLOAD, "DATA1", b"");
    assert_eq!(press(&mut c, &[0]), 3);
    assert_eq!((result(&c), c.read_text(DATA, 9)), (0, "three".into()));
}

#[test]
fn a_button_that_is_held_from_before_says_nothing() {
    let mut c = super::idle_console();
    begin(&mut c, mode::SAVE, "DATA0", b"one");
    c.kernel.pad[0] = CROSS;
    for _ in 0..20 {
        call(&mut c, "sceUtilitySavedataUpdate", &[1]);
    }
    assert_eq!(call(&mut c, "sceUtilitySavedataGetStatus", &[]), 2);
    assert_eq!(press(&mut c, &[CROSS]), 3);
}

#[test]
fn encrypted_saves_are_neither_loaded_nor_written_over() {
    let mut c = super::idle_console();
    let folder = "PSP/SAVEDATA/TEST00001DATA0";
    let sfo = Sfo {
        secure: vec!["DATA.BIN".into()],
        ..Sfo::default()
    };
    let mut sfo = sfo.write();
    // The first byte of the 128 before the last two texts.
    let how = sfo.len() - 128 * 3;
    sfo[how] = 0x21;
    assert!(Sfo::read(&sfo).is_some_and(|sfo| sfo.is_encrypted));
    assert!(c.stick.put(&format!("{folder}/PARAM.SFO"), &sfo, 1));
    assert!(c.stick.put(&format!("{folder}/DATA.BIN"), b"secret", 1));
    for (mode, expected) in [
        (mode::AUTOLOAD, result::LOAD_BROKEN),
        (mode::READ_SECURE, result::READ_BROKEN),
        (mode::AUTOSAVE, result::CAN_NOT_SAVE),
        (mode::WRITE_SECURE, result::CAN_NOT_SAVE),
        (mode::WRITE, result::CAN_NOT_SAVE),
    ] {
        begin(&mut c, mode, "DATA0", b"new");
        assert_eq!(press(&mut c, &[0]), 3);
        assert_eq!(result(&c), expected, "mode {mode}");
        assert!(c.message.take().is_some());
    }
    let data = c.stick.read_all(&format!("{folder}/DATA.BIN"));
    assert_eq!(data.as_deref(), Some(&b"secret"[..]));
}

#[test]
fn messages_give_the_answer() {
    let mut c = super::idle_console();
    let cases = [
        (0x11, &[CROSS][..], 1),
        (0x11, &[RIGHT, CROSS], 2),
        (0x111, &[CROSS], 2),
        (0x11, &[CIRCLE], 3),
        (0x1, &[CROSS], 3),
    ];
    for (options, buttons, expected) in cases {
        c.fill(ASK, 0x300, 0);
        c.write_word(ASK + 8, 1);
        c.write_word(ASK + 52, 1);
        c.write_word(ASK + 572, options);
        text(&mut c, ASK + 60, "Is it so?");
        call(&mut c, "sceUtilityMsgDialogInitStart", &[ASK]);
        assert_eq!(call(&mut c, "sceUtilityMsgDialogGetStatus", &[]), 1);
        for pad in [0].iter().chain(buttons).flat_map(|&button| [button, 0]) {
            assert_eq!(c.kernel.message.status, 2);
            c.kernel.pad[0] = pad;
            call(&mut c, "sceUtilityMsgDialogUpdate", &[1]);
            if c.kernel.message.status == 3 {
                break;
            }
        }
        assert_eq!(call(&mut c, "sceUtilityMsgDialogGetStatus", &[]), 3);
        assert_eq!(c.read_word(ASK + 576), expected, "{options:x} {buttons:x?}");
    }
}

/// What a program does with the memory stick itself. Calls that take time have their results
/// in the thread.
#[test]
fn files_of_programs_keep_to_how_they_were_opened() {
    let mut c = super::idle_console();
    let is_error = |uid: u32| uid & 0x8000_0000 != 0;
    let open = |c: &mut Console, name: &str, flags: u32| {
        let path = text(c, TEXT, name);
        call(c, "sceIoOpen", &[path, flags, 0o777])
    };
    text(&mut c, DATA, "0123456789");
    assert!(is_error(open(&mut c, "ms0:/A/ONE.BIN", 1)));
    let new = open(&mut c, "ms0:/A/ONE.BIN", 0x602);
    assert!(!is_error(new));
    call(&mut c, "sceIoWrite", &[new, DATA, 10]);
    assert_eq!(call(&mut c, "sceIoClose", &[new]), 0);
    assert_eq!(
        c.stick.read_all("a/one.bin").as_deref(),
        Some(&b"0123456789"[..])
    );

    // It is there already, and nobody writes to what is open for reading.
    assert!(is_error(open(&mut c, "ms0:/A/ONE.BIN", 0xA02)));
    let only_read = open(&mut c, "ms0:/a/../A/./ONE.BIN", 0x401);
    call(&mut c, "sceIoWrite", &[only_read, DATA, 5]);
    assert_eq!(c.stick.size("A/ONE.BIN"), 10);

    let folder = text(&mut c, TEXT, "ms0:/A");
    assert_eq!(call(&mut c, "sceIoChdir", &[folder]), 0);
    let at_end = open(&mut c, "one.bin", 0x102);
    call(&mut c, "sceIoWrite", &[at_end, DATA, 3]);
    let expected = Some(&b"0123456789012"[..]);
    assert_eq!(c.stick.read_all("A/ONE.BIN").as_deref(), expected);
    assert!(is_error(open(&mut c, "../../../A:x", 0x602)));

    let from = text(&mut c, TEXT, "ms0:/A/ONE.BIN");
    let to = text(&mut c, TEXT + 64, "TWO.BIN");
    assert_eq!(call(&mut c, "sceIoRename", &[from, to]), 0);
    assert!(c.stick.is_file("A/TWO.BIN") && !c.stick.is_file("A/ONE.BIN"));
}
