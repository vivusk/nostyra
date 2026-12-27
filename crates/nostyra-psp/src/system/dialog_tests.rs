//! Saved games, dialogs and files, with calls as a program makes them.

use super::savedata::{mode, result};
use super::table::hash_of;
use crate::console::Console;
use crate::cpu::reg;
use crate::sfo::Sfo;
use crate::stick::Folder;
use nostyra_core_kit::SavedState;

const CROSS: u32 = 0x4000;
const CIRCLE: u32 = 0x2000;
const RIGHT: u32 = 0x20;
const DOWN: u32 = 0x40;
const LEFT: u32 = 0x80;

/// Where the parameters are, the data, the names of a list, and other texts.
const ASK: u32 = 0x0890_0000;
const DATA: u32 = 0x0891_0000;
const NAMES: u32 = 0x0892_0000;
const TEXT: u32 = 0x0893_0000;

pub fn call(c: &mut Console, name: &str, arguments: &[u32]) -> u32 {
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
    if c.kernel.savedata.status == 3 {
        end(c);
    }
    assert_eq!(call(c, "sceUtilitySavedataInitStart", &[ASK]), 0);
    assert_eq!(call(c, "sceUtilitySavedataGetStatus", &[]), 1);
}

/// The program takes a dialog away that is done.
fn end(c: &mut Console) {
    assert_eq!(call(c, "sceUtilitySavedataShutdownStart", &[]), 0);
    let status = [0; 2].map(|_| call(c, "sceUtilitySavedataGetStatus", &[]));
    assert_eq!(status, [4, 0]);
}

/// Pictures with these buttons, and some more if the dialog goes away. The state at the end.
fn press(c: &mut Console, buttons: &[u32]) -> u32 {
    let mut status = 2;
    for &buttons in buttons {
        for pad in [0, buttons, buttons, buttons] {
            c.kernel.pad[0] = pad;
            call(c, "sceUtilitySavedataUpdate", &[1]);
            status = call(c, "sceUtilitySavedataGetStatus", &[]);
        }
    }
    if status == 2 && c.kernel.savedata.page == 4 {
        for _ in 0..12 {
            call(c, "sceUtilitySavedataUpdate", &[1]);
        }
        status = call(c, "sceUtilitySavedataGetStatus", &[]);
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
    let files = vec![
        (format!("{folder}/PARAM.SFO"), sfo),
        (format!("{folder}/DATA.BIN"), b"secret".to_vec()),
    ];
    assert_eq!(c.stick.put(files, 1), Ok(()));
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

fn begin_message(c: &mut Console, size: u32, options: u32) -> u32 {
    c.fill(ASK, 0x300, 0);
    c.write_word(ASK, size);
    c.write_word(ASK + 8, 1);
    c.write_word(ASK + 52, 1);
    c.write_word(ASK + 572, options);
    text(c, ASK + 60, "Is it so?");
    call(c, "sceUtilityMsgDialogInitStart", &[ASK])
}

/// One picture with a message.
fn update_message(c: &mut Console, pad: u32) -> u32 {
    c.kernel.pad[0] = pad;
    call(c, "sceUtilityMsgDialogUpdate", &[1]);
    call(c, "sceUtilityMsgDialogGetStatus", &[])
}

/// By the same calls in PPSSPP: which button closes which message, the answer, and how long
/// the message stays after it.
#[test]
fn messages_give_the_answer() {
    let cases = [
        (0x11, &[CROSS][..], Some(1)),
        (0x11, &[RIGHT, CROSS], Some(2)),
        (0x111, &[CROSS], Some(2)),
        (0x11, &[CIRCLE], Some(3)),
        (0x1, &[CROSS], None),
        (0x1, &[CIRCLE], Some(3)),
        (0x20, &[CROSS], Some(1)),
        (0xA0, &[CIRCLE], None),
        (0xA0, &[CROSS], Some(1)),
    ];
    for (options, buttons, expected) in cases {
        let mut c = super::idle_console();
        assert_eq!(begin_message(&mut c, 580, options), 0);
        assert_eq!(call(&mut c, "sceUtilityMsgDialogGetStatus", &[]), 1);
        for &button in buttons {
            for pad in [0, button] {
                assert_eq!(update_message(&mut c, pad), 2);
            }
        }
        // The program sees the button only if it is held for longer than most people do.
        for _ in 1..13 {
            assert_eq!(update_message(&mut c, 0), 2);
        }
        let status = update_message(&mut c, 0);
        assert_eq!(status, if expected.is_some() { 3 } else { 2 });
        let answer = c.read_word(ASK + 576);
        assert_eq!(answer, expected.unwrap_or(0), "{options:x} {buttons:x?}");
    }
    // Old programs have something else behind their structure.
    let mut c = super::idle_console();
    begin_message(&mut c, 572, 0x11);
    call(&mut c, "sceUtilityMsgDialogGetStatus", &[]);
    c.write_word(ASK + 576, 77);
    let status = [0, CIRCLE]
        .into_iter()
        .chain([0; 13])
        .map(|pad| update_message(&mut c, pad));
    assert_eq!(status.last(), Some(3));
    assert_eq!(c.read_word(ASK + 576), 77);
}

#[test]
fn there_is_one_dialog_at_a_time() {
    const BUSY: u32 = 0x8011_0001;
    const OTHER: u32 = 0x8011_0005;
    let mut c = super::idle_console();
    for name in ["GetStatus", "Update", "ShutdownStart"] {
        for kind in ["MsgDialog", "Savedata"] {
            let name = format!("sceUtility{kind}{name}");
            assert_eq!(call(&mut c, &name, &[1]), OTHER, "{name}");
        }
    }
    begin(&mut c, mode::LOAD, "DATA0", b"");
    assert_eq!(begin_message(&mut c, 580, 0), BUSY);
    assert_eq!(call(&mut c, "sceUtilityMsgDialogGetStatus", &[]), OTHER);
    assert_eq!(call(&mut c, "sceUtilitySavedataInitStart", &[ASK]), BUSY);
    // Not before it is done.
    assert_eq!(call(&mut c, "sceUtilitySavedataShutdownStart", &[]), BUSY);
    c.write_word(ASK + 48, mode::LOAD);
    assert_eq!(press(&mut c, &[0, CIRCLE]), 3);
    end(&mut c);
    assert_eq!(begin_message(&mut c, 580, 0), 0);
    assert_eq!(call(&mut c, "sceUtilitySavedataGetStatus", &[]), OTHER);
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
    // Not while somebody writes to it.
    assert!(is_error(call(&mut c, "sceIoRename", &[from, to])));
    assert_eq!(call(&mut c, "sceIoClose", &[at_end]), 0);
    assert_eq!(call(&mut c, "sceIoRename", &[from, to]), 0);
    assert!(c.stick.is_file("A/TWO.BIN") && !c.stick.is_file("A/ONE.BIN"));
}

/// A console with a folder that goes away with it.
struct WithFolder {
    c: Console,
    folder: Folder,
}

impl WithFolder {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let mut c = super::idle_console();
        c.stick.attach(&folder.0, 0);
        Self { c, folder }
    }

    /// The same folder with a new console.
    fn restart(&mut self) {
        // The old one writes at its end what it has to.
        self.c = super::idle_console();
        self.c.stick.attach(&self.folder.0, 0);
    }

    fn open(&mut self, name: &str, flags: u32) -> u32 {
        let path = text(&mut self.c, TEXT, name);
        let number = call(&mut self.c, "sceIoOpenAsync", &[path, flags, 0o777]);
        call(&mut self.c, "sceIoWaitAsync", &[number, 0]);
        number
    }

    fn write(&mut self, number: u32, data: &[u8]) -> u32 {
        self.c.write_bytes(DATA, data);
        call(
            &mut self.c,
            "sceIoWrite",
            &[number, DATA, data.len() as u32],
        )
    }

    fn close(&mut self, number: u32) -> u32 {
        call(&mut self.c, "sceIoClose", &[number])
    }

    fn save(&mut self, name: &str, data: &[u8]) {
        let number = self.open(name, 0x602);
        assert_eq!(self.write(number, data), data.len() as u32);
        assert_eq!(self.close(number), 0);
    }

    fn on_disk(&self, name: &str) -> Option<String> {
        let bytes = std::fs::read(self.folder.0.join(name)).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[test]
fn what_is_half_written_is_no_file() {
    let mut it = WithFolder::new("half");
    let old = Some("old old".to_owned());
    for end in 0..4 {
        it.save("ms0:/SAVE.DAT", b"old old");
        let number = it.open("ms0:/SAVE.DAT", 0x602);
        assert_eq!(it.write(number, b"new"), 3);
        match end {
            0 => {
                let path = text(&mut it.c, TEXT, &format!("ms0:/SOME{end}"));
                assert_eq!(call(&mut it.c, "sceIoMkdir", &[path, 0o777]), 0);
                it.save("ms0:/OTHER.DAT", b"other");
            }
            1 => it.c.reset(),
            2 => it.restart(),
            _ => {
                let mut state = vec![0; it.c.state_size()];
                assert!(it.c.save_state(&mut state) && it.c.load_state(&state));
            }
        }
        assert_eq!(it.on_disk("SAVE.DAT"), old, "{end}");
        // Closed at last, it is there, or the program knows that it is not.
        let result = it.close(number);
        let expected = if end == 0 {
            Some("new".into())
        } else {
            old.clone()
        };
        assert_eq!(
            (it.on_disk("SAVE.DAT"), result == 0),
            (expected, end == 0),
            "{end}"
        );
        assert_eq!(
            it.c.stick.look("SAVE.DAT").map(|it| it.size),
            Some(if end == 0 { 3 } else { 7 })
        );
    }
}

#[test]
fn a_loaded_state_does_not_mix_two_saves() {
    let mut it = WithFolder::new("state");
    let number = it.open("ms0:/SAVE.DAT", 0x602);
    it.write(number, b"AAAA");
    let mut state = vec![0; it.c.state_size()];
    assert!(it.c.save_state(&mut state));
    it.write(number, b"AAAA");
    it.close(number);
    it.save("ms0:/SAVE.DAT", b"BBBBBBBB");
    assert!(it.c.load_state(&state));
    assert_ne!(it.write(number, b"AAAA"), 4);
    assert_ne!(it.close(number), 0);
    // It is closed all the same.
    assert_eq!(it.open("ms0:/SAVE.DAT", 1), number);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("BBBBBBBB"));
}

#[test]
fn a_file_is_complete_when_its_closing_begins() {
    let mut it = WithFolder::new("async");
    let number = it.open("ms0:/SAVE.DAT", 0x602);
    it.write(number, b"new");
    // Nobody asks for the result.
    call(&mut it.c, "sceIoCloseAsync", &[number]);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("new"));
}

#[test]
fn an_old_save_outlives_a_disk_that_takes_nothing() {
    let mut it = WithFolder::new("refuses");
    it.save("ms0:/SAVE.DAT", b"old");
    let blocked = it.folder.0.join("NEW.DAT.nostyra.tmp");
    std::fs::create_dir(&blocked).expect("there is room");
    let number = it.open("ms0:/NEW.DAT", 0x602);
    it.write(number, b"new");
    assert_ne!(it.close(number), 0);
    assert!(it.c.message.take().is_some());
    let old = text(&mut it.c, TEXT, "ms0:/SAVE.DAT");
    assert_ne!(call(&mut it.c, "sceIoRemove", &[old]), 0);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("old"));
    std::fs::remove_dir(&blocked).expect("it is empty");
    let new = text(&mut it.c, TEXT + 64, "ms0:/NEW.DAT");
    assert_eq!(call(&mut it.c, "sceIoRename", &[new, old]), 0);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("new"));
    assert_eq!(it.on_disk("NEW.DAT"), None);
}

#[test]
fn a_file_is_not_emptied_for_nothing() {
    let mut it = WithFolder::new("nothing");
    it.save("ms0:/SAVE.DAT", b"precious");
    while (it.open("ms0:/SAVE.DAT", 1) as i32) >= 0 {}
    assert!((it.open("ms0:/SAVE.DAT", 0x602) as i32) < 0);
    it.restart();
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("precious"));

    // Pictures with wrong sizes, which are too large together.
    begin(&mut it.c, mode::AUTOSAVE, "DATA0", b"precious");
    assert_eq!((press(&mut it.c, &[0]), result(&it.c)), (3, 0));
    begin(&mut it.c, mode::AUTOSAVE, "DATA0", b"new");
    for at in [1412, 1428, 1444] {
        it.c.write_word(ASK + at, 0x0880_0000);
        it.c.write_word(ASK + at + 8, u32::MAX);
    }
    assert_eq!(press(&mut it.c, &[0]), 3);
    assert_eq!(result(&it.c), result::CAN_NOT_SAVE);
    it.restart();
    let folder = "PSP/SAVEDATA/TEST00001DATA0";
    assert_eq!(
        it.on_disk(&format!("{folder}/DATA.BIN")).as_deref(),
        Some("precious")
    );
    assert_eq!(it.on_disk(&format!("{folder}/ICON0.PNG")), None);
}

#[test]
fn a_save_whose_parameters_cannot_be_read_stays() {
    let mut it = WithFolder::new("parameters");
    begin(&mut it.c, mode::AUTOSAVE, "DATA0", b"precious");
    assert_eq!((press(&mut it.c, &[0]), result(&it.c)), (3, 0));
    let folder = it.folder.0.join("PSP/SAVEDATA/TEST00001DATA0");
    std::fs::write(folder.join("PARAM.SFO"), b"something else").expect("it can be written");
    it.restart();
    begin(&mut it.c, mode::AUTOSAVE, "DATA0", b"new");
    assert_eq!(press(&mut it.c, &[0]), 3);
    assert_eq!(result(&it.c), result::CAN_NOT_SAVE);
    assert_eq!(
        std::fs::read(folder.join("DATA.BIN")).ok().as_deref(),
        Some(&b"precious"[..])
    );
}

#[test]
fn a_list_can_be_shorter_after_a_state_was_loaded() {
    let mut c = super::idle_console();
    for save in ["DATA0", "DATA1", "DATA2"] {
        begin(&mut c, mode::AUTOSAVE, save, b"old");
        assert_eq!(press(&mut c, &[0]), 3);
    }
    for (kept, page) in [(1, 1), (0, 3)] {
        begin(&mut c, mode::LIST_SAVE, "", b"new");
        // The saves of the game, not those that the program names.
        c.write_word(ASK + 96, 0);
        assert_eq!(press(&mut c, &[0, DOWN, DOWN]), 2);
        let count = c.stick.list("PSP/SAVEDATA").len();
        for save in (kept..count).map(|i| format!("PSP/SAVEDATA/TEST00001DATA{i}")) {
            for entry in c.stick.list(&save) {
                assert!(c.stick.remove(&format!("{save}/{}", entry.name)));
            }
            assert!(c.stick.remove_directory(&save));
        }
        assert_eq!(press(&mut c, &[0]), 2);
        let dialog = c.kernel.savedata;
        assert_eq!((dialog.page, dialog.chosen.min(kept as u32)), (page, 0));
        // A notice only has a way back.
        press(&mut c, &[CROSS, CIRCLE, CIRCLE]);
        assert!(!c.stick.is_directory("PSP/SAVEDATA/TEST00001"));
    }
}

#[test]
fn letters_of_other_countries_stay_apart() {
    let mut it = WithFolder::new("letters");
    let names = [
        &b"ms0:/\x83\x81\xB1.DAT\0"[..],
        b"ms0:/\x83\x82\xB2.DAT\0",
        b"ms0:/\xC3\xA9%.DAT\0",
    ];
    for (i, name) in names.iter().enumerate() {
        it.c.write_bytes(TEXT, name);
        let number = call(&mut it.c, "sceIoOpenAsync", &[TEXT, 0x602, 0o777]);
        call(&mut it.c, "sceIoWaitAsync", &[number, 0]);
        it.write(number, &[b'0' + i as u8]);
        assert_eq!(it.close(number), 0);
    }
    assert_eq!(it.on_disk("%83%81%B1.DAT").as_deref(), Some("0"));
    it.restart();
    let root = text(&mut it.c, TEXT, "ms0:/");
    let number = call(&mut it.c, "sceIoDopen", &[root]);
    let mut seen = Vec::new();
    for _ in names {
        call(&mut it.c, "sceIoDread", &[number, DATA]);
        let name = it.c.read_bytes(DATA + 88, 12);
        seen.push(
            name.into_iter()
                .take_while(|&byte| byte != 0)
                .collect::<Vec<u8>>(),
        );
    }
    let expected = names.map(|name| name[5..name.len() - 1].to_vec());
    assert_eq!(seen, expected);
}

/// The errors are those that PPSSPP gives for the same calls.
#[test]
fn files_tell_what_is_wrong() {
    const BAD: u32 = 0x8002_0323;
    const BUSY: u32 = 0x8002_0329;
    let mut it = WithFolder::new("errors");
    let number = it.open("ms0:/A.BIN", 0x602);
    assert_eq!(it.write(number, b"0123456789"), 10);
    let c = &mut it.c;
    assert_eq!(call(c, "sceIoRead", &[number, DATA, 5]), BAD);
    assert_eq!(call(c, "sceIoWrite", &[number, 0, 5]), 0x8001_0016);
    assert_eq!(
        call(c, "sceIoWrite", &[number, DATA, u32::MAX]),
        0x8002_00D3
    );
    let name = text(c, TEXT, "ms0:/A.BIN");
    assert_eq!(call(c, "sceIoRemove", &[name]), 0x8001_000D);
    assert_eq!(it.close(number), 0);
    it.save("ms0:/B.BIN", b"b");

    let c = &mut it.c;
    let other = text(c, TEXT + 64, "ms0:/B.BIN");
    assert_eq!(call(c, "sceIoRename", &[name, other]), 0x8001_0011);
    let nowhere = text(c, TEXT + 128, "xyz:/A.BIN");
    assert_eq!(call(c, "sceIoOpenAsync", &[nowhere, 1, 0]), 3);
    call(c, "sceIoWaitAsync", &[3, DATA]);
    assert_eq!(c.read_word(DATA), 0x8002_0321);

    // Until the program has fetched a result, there is nothing else.
    let number = it.open("ms0:/A.BIN", 1);
    let c = &mut it.c;
    assert_eq!(call(c, "sceIoReadAsync", &[number, DATA, 4]), 0);
    for (name, a, b) in [
        ("sceIoRead", DATA, 4),
        ("sceIoReadAsync", DATA, 4),
        ("sceIoLseek32", 0, 0),
        ("sceIoCloseAsync", 0, 0),
    ] {
        assert_eq!(call(c, name, &[number, a, b]), BUSY, "{name}");
    }
    call(c, "sceIoWaitAsync", &[number, DATA + 16]);
    assert_eq!(
        (c.read_word(DATA + 16), c.read_text(DATA, 4)),
        (4, "0123".into())
    );
    assert_eq!(call(c, "sceIoLseek32", &[number, 0, 7]), 0x8002_0324);
    for name in ["sceIoDread", "sceIoDclose"] {
        assert_eq!(call(c, name, &[number, DATA]), BAD, "{name}");
    }
    assert_eq!(it.close(number), 0);
    assert_eq!((it.close(number), it.close(1)), (BAD, 0x8002_00D1));
}

fn reload(c: &mut Console) -> bool {
    let mut state = vec![0; c.state_size()];
    c.save_state(&mut state) && c.load_state(&state)
}

/// PPSSPP takes the next dialog 1 ms after `ShutdownStart`, without any `GetStatus`.
#[test]
fn a_dialog_that_was_shut_down_does_not_block_the_next_one() {
    let mut it = WithFolder::new("shutdown");
    let c = &mut it.c;
    begin(c, mode::AUTOSAVE, "DATA0", b"old");
    assert_eq!(press(c, &[0]), 3);
    assert_eq!(call(c, "sceUtilitySavedataShutdownStart", &[]), 0);
    // The program goes on and does not ask any more. Much later it saves again.
    c.clock += 60 * crate::clock::SECOND;
    text(c, DATA, "new");
    let started = call(c, "sceUtilitySavedataInitStart", &[ASK]);
    // If it does not look at the result, it sees a dialog that has ended well.
    let seen = [0; 3].map(|_| {
        call(c, "sceUtilitySavedataUpdate", &[1]);
        call(c, "sceUtilitySavedataGetStatus", &[])
    });
    let on_disk = it.on_disk("PSP/SAVEDATA/TEST00001DATA0/DATA.BIN");
    assert_eq!(
        started,
        0,
        "states {seen:?}, result {:#x}, on disk {on_disk:?}",
        result(&it.c)
    );
}

/// PPSSPP: circle closes it, whatever lies behind the 572 bytes.
#[test]
fn a_message_of_an_old_program_can_be_closed() {
    for behind in [0, 0x10, 0x20, 0x80, 0x90, u32::MAX] {
        let mut c = super::idle_console();
        assert_eq!(begin_message(&mut c, 572, behind), 0);
        let pads = [0, 0, 0, CIRCLE].into_iter().chain([0; 20]);
        let is_closed = pads.map(|pad| update_message(&mut c, pad)).last() == Some(3);
        assert!(is_closed, "{behind:#x}");
    }
}

/// PPSSPP has the file afterwards.
#[test]
fn a_file_that_is_closed_too_early_is_not_lost() {
    let mut it = WithFolder::new("early");
    it.save("ms0:/SAVE.DAT", b"old");
    let number = it.open("ms0:/SAVE.DAT", 0x602);
    it.c.write_bytes(DATA, b"new");
    assert_eq!(call(&mut it.c, "sceIoWriteAsync", &[number, DATA, 3]), 0);
    call(&mut it.c, "sceIoCloseAsync", &[number]);
    assert_eq!(call(&mut it.c, "sceIoWaitAsync", &[number, DATA + 16]), 0);
    let before = it.on_disk("SAVE.DAT");
    it.restart();
    assert_eq!(
        (before.as_deref(), it.on_disk("SAVE.DAT").as_deref()),
        (Some("new"), Some("new"))
    );
}

/// A handle that the program has wanted to close does not hold up the next one.
#[test]
fn a_file_that_was_closed_too_early_can_be_written_again() {
    let mut it = WithFolder::new("again");
    let first = it.open("ms0:/SAVE.DAT", 0x602);
    it.c.write_bytes(DATA, b"one");
    assert_eq!(call(&mut it.c, "sceIoWriteAsync", &[first, DATA, 3]), 0);
    assert_eq!(call(&mut it.c, "sceIoCloseAsync", &[first]), 0x8002_0329);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("one"));
    it.save("ms0:/SAVE.DAT", b"second");
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("second"));
    // The first one is still open, as in PPSSPP, and closes when it is asked again.
    assert_eq!(call(&mut it.c, "sceIoWaitAsync", &[first, DATA + 16]), 0);
    assert_eq!(it.close(first), 0);
    assert_eq!(it.on_disk("SAVE.DAT").as_deref(), Some("second"));
}

fn encrypted(long: usize) -> Vec<u8> {
    let sfo = Sfo {
        secure: vec!["DATA.BIN".into()],
        ..Sfo::default()
    };
    let mut sfo = sfo.write();
    let how = sfo.len() - 128 * 3;
    sfo[how] = 0x21;
    if long > 0 {
        // Values begin later.
        let values = u32::from_le_bytes(sfo[12..16].try_into().expect("four")) as usize;
        sfo.splice(values..values, vec![0; long]);
        sfo[12..16].copy_from_slice(&((values + long) as u32).to_le_bytes());
    }
    sfo
}

#[test]
fn encrypted_saves_stay_whatever_their_parameters_look_like() {
    let folder = "PSP/SAVEDATA/TEST00001DATA0";
    let good = encrypted(0);
    let mut wrong = Vec::new();
    let mut cases = vec![("long".to_owned(), encrypted(0x1_0000))];
    for end in (100..good.len()).step_by(700).chain([good.len() - 1]) {
        cases.push((format!("cut at {end}"), good[..end].to_vec()));
    }
    for (name, sfo) in cases {
        let mut c = super::idle_console();
        let files = vec![
            (format!("{folder}/PARAM.SFO"), sfo),
            (format!("{folder}/DATA.BIN"), b"secret".to_vec()),
        ];
        assert_eq!(c.stick.put(files, 1), Ok(()));
        begin(&mut c, mode::AUTOSAVE, "DATA0", b"new");
        press(&mut c, &[0]);
        let data = c.stick.read_all(&format!("{folder}/DATA.BIN"));
        if data.as_deref() != Some(&b"secret"[..]) || result(&c) != result::CAN_NOT_SAVE {
            wrong.push(name);
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn a_damaged_message_ends() {
    let mut c = super::idle_console();
    begin_message(&mut c, 580, 0x11);
    call(&mut c, "sceUtilityMsgDialogGetStatus", &[]);
    (c.kernel.message.page, c.kernel.message.left) = (4, 0);
    assert!(reload(&mut c));
    let status = [0; 40].map(|_| update_message(&mut c, CIRCLE));
    assert_eq!(status[39], 3);
}

#[test]
fn a_damaged_savedata_dialog_ends() {
    for page in [4, 5, u32::MAX] {
        let mut c = super::idle_console();
        begin(&mut c, mode::SAVE, "DATA0", b"one");
        (c.kernel.savedata.page, c.kernel.savedata.left) = (page, 0);
        assert!(reload(&mut c));
        assert_eq!(press(&mut c, &[0, CIRCLE, CROSS, CIRCLE]), 3, "{page}");
    }
}

#[test]
fn a_damaged_clock_does_no_harm() {
    for name in [
        "sceRtcGetCurrentTick",
        "sceKernelLibcTime",
        "sceKernelLibcGettimeofday",
        "sceRtcGetCurrentClockLocalTime",
    ] {
        if hash_of(name).is_none() {
            println!("no {name}");
            continue;
        }
        for clock in [u64::MAX, u64::MAX / 1_000_000, 1 << 62] {
            let mut c = super::idle_console();
            c.clock = clock;
            assert!(reload(&mut c));
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                call(&mut c, name, &[DATA, 0]);
            }));
            assert!(done.is_ok(), "{name} {clock:x}");
        }
    }
}

#[test]
fn a_damaged_block_does_no_harm() {
    let mut c = super::idle_console();
    c.kernel
        .add(super::object::BLOCK, [0; 32], [0x0900_0000, 0xFFFF_FF00]);
    assert!(reload(&mut c));
    call(&mut c, "sceKernelMaxFreeMemSize", &[]);
}

/// The keyboard, with a text of the program in it.
fn begin_keyboard(c: &mut Console, kinds: u32, text: &str, limit: u32, room: u32) {
    const FIELD: u32 = ASK + 0x100;
    let wide = |text: &str| -> Vec<u8> {
        let letters = text.encode_utf16().chain([0]);
        letters.flat_map(u16::to_le_bytes).collect()
    };
    c.write_bytes(TEXT, &wide("What name?"));
    c.write_bytes(TEXT + 0x100, &wide(text));
    c.write_bytes(TEXT + 0x200, &[0xEE; 64]);
    for (i, word) in [64, 1, 1].into_iter().enumerate() {
        c.write_word(ASK + 4 * i as u32, word);
    }
    c.write_word(ASK + 48, 1);
    c.write_word(ASK + 52, FIELD);
    let field = [
        0,
        0,
        2,
        0,
        kinds,
        1,
        0,
        TEXT,
        TEXT + 0x100,
        room,
        TEXT + 0x200,
        0,
        limit,
    ];
    for (i, word) in field.into_iter().enumerate() {
        c.write_word(FIELD + 4 * i as u32, word);
    }
    assert_eq!(call(c, "sceUtilityOskInitStart", &[ASK]), 0);
    assert_eq!(call(c, "sceUtilityOskGetStatus", &[]), 1);
}

/// Presses buttons one after the other. What the program has then, and the result, once the
/// keyboard is done.
fn type_all(c: &mut Console, buttons: &[u32]) -> Option<(String, u32)> {
    let pads = buttons.iter().flat_map(|button| [&0, button]);
    for &pad in pads.chain(&[0; 14]) {
        c.kernel.pad[0] = pad;
        assert_eq!(call(c, "sceUtilityOskUpdate", &[1]), 0);
    }
    if call(c, "sceUtilityOskGetStatus", &[]) != 3 {
        return None;
    }
    let bytes = c.read_bytes(TEXT + 0x200, 64);
    let letters = bytes.as_chunks::<2>().0.iter();
    let letters = letters.map(|unit| u16::from_le_bytes(*unit));
    let letters: Vec<u16> = letters.take_while(|letter| *letter != 0).collect();
    let result = c.read_word(ASK + 0x100 + 44);
    Some((String::from_utf16_lossy(&letters), result))
}

const START: u32 = 8;
const SELECT: u32 = 1;
const SQUARE: u32 = 0x8000;
const TRIANGLE: u32 = 0x1000;

#[test]
fn names_can_be_typed() {
    let typed = |kinds, text, [limit, room]: [u32; 2], buttons: &[u32]| {
        let mut c = super::idle_console();
        begin_keyboard(&mut c, kinds, text, limit, room);
        let typed = type_all(&mut c, buttons).expect("it is done");
        assert_eq!(call(&mut c, "sceUtilityOskShutdownStart", &[]), 0);
        typed
    };
    let done = |text: &str| (text.to_owned(), 2);
    let usual = [8, 16];
    // The first key is a small q, and the text goes on where it was.
    let buttons = [CROSS, RIGHT, CROSS, DOWN, CROSS, START];
    assert_eq!(typed(0, "Ab", usual, &buttons), done("Abqws"));
    let buttons = [CIRCLE, CIRCLE, CIRCLE, SQUARE, SELECT, CROSS, START];
    assert_eq!(typed(0, "Ab", usual, &buttons), done(" Q"));
    // The limit, or the room of the program with its zero.
    let buttons = [CROSS, CROSS, CROSS, CROSS, START];
    assert_eq!(typed(0, "Ab", [4, 16], &buttons), done("Abqq"));
    assert_eq!(typed(0, "Ab", [30, 6], &buttons), done("Abqqq"));
    assert_eq!(typed(0, "Abcdefgh", [4, 16], &[START]), done("Abcd"));
    // Only digits, and only large letters.
    let buttons = [CROSS, SELECT, RIGHT, CROSS, START];
    assert_eq!(typed(1, "", usual, &buttons), done("12"));
    assert_eq!(typed(8, "", usual, &[CROSS, START]), done("Q"));
    // Letters and digits are on the same page.
    assert_eq!(
        typed(9, "", usual, &[CROSS, 0x10, CROSS, START]),
        done("Q1")
    );
    // Names in Japanese.
    let buttons = [CROSS, RIGHT, CROSS, SELECT, CROSS, START];
    assert_eq!(typed(0x1000, "ゆ", usual, &buttons), done("ゆさしぢ"));
    assert_eq!(typed(0x4000, "", usual, &[CROSS, START]), done("サ"));
    // Nothing is written without room, or if the player does not want to.
    let nothing = "\u{EEEE}".repeat(32);
    assert_eq!(typed(0, "Ab", [8, 0], &[START]), done(&nothing));
    let cancelled = typed(0, "Ab", usual, &[CROSS, TRIANGLE]);
    assert_eq!(cancelled, (nothing, 1));
}

/// What is typed when the buttons are held for so many pictures each.
fn hold_all(kinds: u32, text: &str, held: &[(u32, usize)]) -> String {
    let mut c = super::idle_console();
    begin_keyboard(&mut c, kinds, text, 0, 32);
    for &(button, pictures) in held {
        for pad in [0].into_iter().chain(vec![button; pictures]) {
            c.kernel.pad[0] = pad;
            assert_eq!(call(&mut c, "sceUtilityOskUpdate", &[1]), 0);
        }
    }
    type_all(&mut c, &[START]).expect("it is done").0
}

#[test]
fn held_buttons_do_it_again() {
    assert_eq!(hold_all(0, "", &[(CROSS, 15)]), "q");
    assert_eq!(hold_all(0, "", &[(CROSS, 40)]), "qqqqqq");
    assert_eq!(hold_all(0, "Abcdef", &[(CIRCLE, 26)]), "Ab");
    assert_eq!(hold_all(0, "", &[(RIGHT, 21), (CROSS, 1)]), "r");
    // One page more, however long it is held.
    assert_eq!(hold_all(0, "", &[(SELECT, 40), (CROSS, 1)]), "Q");
    // What is held from before does nothing.
    let mut c = super::idle_console();
    begin_keyboard(&mut c, 0, "", 0, 32);
    for _ in 0..40 {
        c.kernel.pad[0] = CROSS;
        call(&mut c, "sceUtilityOskUpdate", &[1]);
    }
    assert_eq!(type_all(&mut c, &[START]), Some((String::new(), 2)));
}

#[test]
fn every_sign_that_a_program_wants_has_a_key() {
    let all = |kinds: u32, wanted: &dyn Fn(char) -> bool| {
        let mut c = super::idle_console();
        begin_keyboard(&mut c, kinds, "", 0, 256);
        let mut found = std::collections::BTreeSet::new();
        let first = c.kernel.keyboard.values[1];
        loop {
            for place in 0..48 {
                c.kernel.keyboard.chosen = place;
                for pad in [0, CROSS, 0, CIRCLE] {
                    c.kernel.pad[0] = pad;
                    call(&mut c, "sceUtilityOskUpdate", &[1]);
                    found.extend(char::from_u32(c.kernel.typed[0].into()).filter(|&it| it != '\0'));
                }
            }
            for pad in [0, SELECT] {
                c.kernel.pad[0] = pad;
                call(&mut c, "sceUtilityOskUpdate", &[1]);
            }
            if c.kernel.keyboard.values[1] == first {
                break;
            }
        }
        let missing: String = ('!'..='~')
            .chain('ぁ'..='ん')
            .chain('ァ'..='ヴ')
            // Letters that nobody writes any more.
            .filter(|it| !"ゐゑヰヱ".contains(*it))
            .filter(|&it| wanted(it) && !found.contains(&it))
            .collect();
        assert_eq!(missing, "", "{kinds:x}");
        found
    };
    all(0, &|_| true);
    all(2, &|it| it.is_ascii_punctuation());
    all(0x8_0000, &|it| it.is_ascii());
    let hiragana = all(0x1000, &|it| ('ぁ'..='ん').contains(&it));
    let katakana = all(0x4000, &|it| ('ァ'..='ヴ').contains(&it));
    assert!(!hiragana.contains(&'ア') && !katakana.contains(&'あ'));
    assert!(hiragana.contains(&'ー') && katakana.contains(&'ー'));
    // Nothing that the program does not take.
    assert!(all(15, &|it| it.is_ascii()).iter().all(char::is_ascii));
    // The choice does not go where nothing is.
    let buttons = [(DOWN, 1), (LEFT, 1), (CROSS, 1), (RIGHT, 1), (CROSS, 1)];
    assert_eq!(hold_all(1, "", &buttons), "01");
}

#[test]
fn half_letters_are_not_left() {
    assert_eq!(hold_all(0, "A\u{1F600}", &[(CIRCLE, 1)]), "A");
    // The room ends in the middle of one.
    let mut c = super::idle_console();
    begin_keyboard(&mut c, 0, "A\u{1F600}", 2, 32);
    assert_eq!(type_all(&mut c, &[START]), Some(("A".to_owned(), 2)));
}

#[test]
fn the_size_of_the_keyboard_s_parameters() {
    for (size, result) in [(60, 0x8011_0004), (64, 0), (68, 0)] {
        let mut c = super::idle_console();
        c.write_word(ASK, size);
        assert_eq!(call(&mut c, "sceUtilityOskInitStart", &[ASK]), result);
    }
}

#[test]
fn what_is_typed_is_in_a_state() {
    let mut c = super::idle_console();
    begin_keyboard(&mut c, 0, "Ab", 8, 16);
    assert_eq!(type_all(&mut c, &[CROSS, SELECT]), None);
    let mut state = vec![0; c.state_size()];
    assert!(c.save_state(&mut state));
    let mut other = super::idle_console();
    assert!(other.load_state(&state));
    let typed = type_all(&mut other, &[CROSS, START]);
    assert_eq!(typed, Some(("AbqQ".to_owned(), 2)));
}

#[test]
fn the_player_can_leave_what_is_not_there() {
    let mut c = super::idle_console();
    assert_eq!(call(&mut c, "sceUtilityNetconfInitStart", &[ASK]), 0);
    assert_eq!(call(&mut c, "sceUtilityNetconfGetStatus", &[]), 1);
    for pad in [0, CIRCLE].into_iter().chain([0; 13]) {
        assert_eq!(call(&mut c, "sceUtilityNetconfGetStatus", &[]), 2);
        c.kernel.pad[0] = pad;
        assert_eq!(call(&mut c, "sceUtilityNetconfUpdate", &[1]), 0);
    }
    assert_eq!(call(&mut c, "sceUtilityNetconfGetStatus", &[]), 3);
    assert_eq!(result(&c), 2);
}
