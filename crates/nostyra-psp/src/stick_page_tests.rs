//! The memory stick that a page keeps.

use nostyra_core_kit::{Machine, SavedState};

use super::*;
use crate::console::Console;
use crate::system::idle_console;

const DATA: &str = "PSP/SAVEDATA/TEST00001DATA0/DATA.BIN";
const SFO: &str = "PSP/SAVEDATA/TEST00001DATA0/PARAM.SFO";

fn file<'a>(path: &'a str, bytes: &'a [u8]) -> KeptFile<'a> {
    KeptFile {
        path,
        time: 1000,
        bytes,
    }
}

fn names(stick: &Stick) -> Vec<&str> {
    let files = stick.complete_files().into_iter();
    files.map(|file| file.path).collect()
}

fn put(stick: &mut Stick, files: &[(&str, &[u8])]) {
    let files = files.iter();
    let files = files.map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()));
    assert_eq!(stick.put(files.collect(), 5), Ok(()));
    assert_eq!(stick.flush(), Ok(()));
}

#[test]
fn the_version_rises_only_with_complete_files() {
    let mut stick = Stick::default();
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 0));
    put(&mut stick, &[(DATA, b"one"), (SFO, b"about")]);
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 1));
    let whole = [file(DATA, b"one"), file(SFO, b"about")].map(|it| KeptFile { time: 5, ..it });
    assert_eq!(stick.complete_files(), whole);

    // Drafts, also of new files, and directories are not among them.
    assert!(stick.write(DATA, 1, b"XX", 6));
    assert_eq!(stick.begin("PSP/GAME/NOSTYRA/NEW", 6), Ok(()));
    assert_eq!(stick.make_directory("PSP/PHOTO", 6), Ok(()));
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 1));
    assert_eq!(stick.complete_files(), whole);
    stick.discard_drafts();
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 1));

    assert!(stick.write(DATA, 1, b"XX", 6) && stick.commit(DATA));
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 2));
    assert_eq!(stick.complete_files()[0].bytes, b"oXX");
    assert!(stick.rename(DATA, "PSP/SAVEDATA/TEST00001DATA0/OTHER", 7));
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 3));
    assert!(stick.remove(SFO));
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 4));
    assert_eq!(names(&stick), ["PSP/SAVEDATA/TEST00001DATA0/OTHER"]);
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 4));
}

#[test]
fn files_come_back_as_they_were() {
    let mut stick = Stick::default();
    let files = [
        // Written by others: small letters, and one that the console does not have.
        file("psp/SaveData/Test\u{e9}/data.bin", b"one"),
        file("psp/SaveData/Test\u{e9}/EMPTY", b""),
        file(SFO, b"about"),
    ];
    assert_eq!(stick.take_in(&files, 3600), Ok(()));
    assert_eq!((stick.flush(), stick.version()), (Ok(()), 0));
    let mut back = stick.complete_files();
    back.sort_by_key(|file| !file.path.starts_with("psp"));
    assert_eq!(back, files);
    let folder = "PSP/SAVEDATA/TEST%C3%A9";
    let entry = stick.look(&format!("{folder}/DATA.BIN"));
    assert_eq!(entry.and_then(|entry| entry.time), Some(4600));

    // New ones get into the same folder, and old ones keep their names.
    let [new, old] = ["NEW", "DATA.BIN"].map(|name| format!("{folder}/{name}"));
    put(&mut stick, &[(&new, b"new"), (&old, b"two")]);
    assert_eq!(stick.version(), 1);
    let names = names(&stick);
    for name in ["NEW", "data.bin"] {
        let name = format!("psp/SaveData/Test\u{e9}/{name}");
        assert!(names.contains(&&*name), "{name} {names:?}");
    }
    assert_eq!(names.len(), 4);
}

#[test]
fn nothing_from_outside_is_trusted() {
    let mut stick = Stick::default();
    let long = "a/".repeat(5000);
    let bad = [
        "",
        "/",
        "/PSP/A",
        "PSP//A",
        "PSP/",
        "..",
        "PSP/../A",
        "PSP\\A",
        "C:/A",
        "PSP/NUL",
        "PSP/A.",
        "PSP/%2E%2E/A",
        "PSP%2FA",
        "PSP/B/X.nostyra.tmp",
        "slot1.state",
        "memory-stick.web.tmp",
        &long,
        // Beside and below a file.
        "PSP/a",
        "PSP/A\0",
        "PSP/A/B",
    ];
    let mut files = vec![file("PSP/A", b"good")];
    files.extend(bad.map(|name| KeptFile {
        time: u64::MAX,
        ..file(name, b"bad")
    }));
    assert_eq!(stick.take_in(&files, i64::MIN), Ok(()));
    assert_eq!(stick.complete_files()[0].bytes, b"good");
    assert_eq!(names(&stick), ["PSP/A"]);
    assert_eq!((stick.list("").len(), stick.version()), (1, 0));

    let half = vec![1; MOST_BYTES / 2 + 1];
    let mut full = Stick::default();
    assert!(full
        .take_in(&[file("A", &half), file("B", &half)], 0)
        .is_err());
    let many: Vec<String> = (0..MOST_FILES).map(|i| format!("PSP/{i}")).collect();
    let many: Vec<_> = many.iter().map(|name| file(name, b"")).collect();
    assert!(Stick::default().take_in(&many, 0).is_err());
    assert_eq!(Stick::default().take_in(&many[..MOST_FILES / 2], 0), Ok(()));
}

#[test]
fn a_full_stick_loses_nothing() {
    let mut stick = Stick::default();
    let half = vec![1; MOST_BYTES / 2];
    assert_eq!(stick.take_in(&[file(DATA, &half)], 0), Ok(()));
    put(&mut stick, &[(SFO, &half)]);
    // There is no folder that they could be read from again.
    assert!(stick.put(vec![("C".into(), vec![1])], 1).is_err());
    assert_eq!(stick.flush(), Ok(()));
    let sizes = stick.complete_files().into_iter().map(|it| it.bytes.len());
    assert_eq!(sizes.sum::<usize>(), MOST_BYTES);
    assert_eq!(stick.version(), 1);
}

#[test]
fn states_and_resets_leave_the_stick_as_it_is() {
    let mut console = idle_console();
    let old = [file(DATA, b"old"), file(SFO, b"about")];
    assert_eq!(console.set_kept_files(&old), Ok(()));
    assert_eq!(console.kept_files_version(), 0);
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));

    put(&mut console.stick, &[(DATA, b"new")]);
    assert!(console.stick.write(SFO, 0, b"half", 9));
    assert!(console.load_state(&state));
    let is_new = |console: &Console| {
        let files = console.kept_files();
        let bytes: Vec<&[u8]> = files.iter().map(|file| file.bytes).collect();
        bytes == [&b"new"[..], b"about"] && console.kept_files_version() == 1
    };
    assert!(is_new(&console));
    Machine::reset(&mut console);
    assert!(console.save_stick() && is_new(&console));
}

#[test]
fn a_folder_is_enough() {
    let folder = super::super::Folder::new("page");
    let mut console = idle_console();
    console.set_save_directory(&folder.0);
    put(&mut console.stick, &[(DATA, b"one")]);
    assert_eq!(console.kept_files_version(), 0);
    assert_eq!(console.kept_files(), []);
}
