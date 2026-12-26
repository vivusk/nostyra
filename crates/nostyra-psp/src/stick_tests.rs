//! The memory stick in a folder of the computer.

use super::*;

/// A new folder of its own for each test, which goes away with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("nostyra-psp-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("there is a place for tests");
        Self(folder)
    }

    fn stick(&self) -> Stick {
        let mut stick = Stick::default();
        stick.attach(&self.0, 0);
        stick
    }

    /// All files, with what they hold.
    fn content(&self) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("it is there").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.strip_prefix(&self.0).expect("it is in there");
                    let parts = name.iter().map(|part| part.to_string_lossy());
                    let name = parts.collect::<Vec<_>>().join("/");
                    found.push((name, std::fs::read(&path).expect("it can be read")));
                }
            }
        }
        found.sort();
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn files_are_there_the_next_time() {
    let folder = Folder::new("next");
    let name = "PSP/SAVEDATA/TEST00001DATA0/Data.bin";
    let mut stick = folder.stick();
    assert!(stick.put(name, b"one", 5));
    assert!(stick.write(name, 5, b"two", 6));
    assert_eq!(folder.content(), []);
    stick.flush().expect("it can be written");
    assert_eq!(folder.content(), [(name.into(), b"one\0\0two".to_vec())]);

    let mut again = folder.stick();
    let other = "psp/savedata/test00001data0/DATA.BIN";
    assert_eq!(again.size(other), 8);
    assert_eq!(again.read(other, 2, 4).as_deref(), Some(&b"e\0\0t"[..]));
    let list = again.list("PSP/savedata");
    assert_eq!(list.len(), 1);
    assert!(list[0].is_directory && list[0].name == "TEST00001DATA0");
    // It keeps the name that it has.
    assert!(again.put(other, b"new", 7));
    drop(again);
    assert_eq!(folder.content(), [(name.into(), b"new".to_vec())]);

    let mut last = folder.stick();
    assert!(!last.remove_directory("PSP/SAVEDATA/TEST00001DATA0"));
    assert!(last.remove(name));
    assert!(last.remove_directory("PSP/SAVEDATA/TEST00001DATA0"));
    assert_eq!(folder.content(), []);
}

#[test]
fn no_name_leads_out_of_the_folder() {
    let folder = Folder::new("names");
    let mut stick = folder.stick();
    let long = "a".repeat(200);
    for name in [
        "../out",
        "..",
        "a/../../out",
        "/etc/x",
        "a//b",
        "C:x",
        "a\\b",
        "nul",
        "COM1.txt",
        "a.",
        "b ",
        "a\0b",
        "what?",
        "",
        &long,
    ] {
        assert!(!stick.put(name, b"no", 1), "{name:?}");
    }
    assert!(!stick.make_directory("a/../b", 1));
    stick.flush().expect("there is nothing to write");
    assert_eq!(folder.content(), []);
}

#[test]
fn an_old_file_stays_if_the_new_one_cannot_be_written() {
    let folder = Folder::new("fails");
    let mut stick = folder.stick();
    assert!(stick.put("A/ONE", b"old one", 1) && stick.put("A/TWO", b"old two", 1));
    stick.flush().expect("it can be written");
    let expected = folder.content();
    // The second one cannot be made, because something else has its place.
    let blocked = folder.0.join(format!("A/TWO{UNFINISHED}"));
    std::fs::create_dir(&blocked).expect("there is room");
    assert!(stick.put("A/ONE", b"new one", 2) && stick.put("A/TWO", b"new two", 2));
    assert!(stick.flush().is_err());
    assert_eq!(folder.content(), expected);
    // Nothing is lost: it works later.
    std::fs::remove_dir(&blocked).expect("it is empty");
    stick.flush().expect("it can be written now");
    assert_eq!(folder.content()[1].1, b"new two");
}

#[test]
fn a_stick_has_an_end() {
    let mut stick = Stick::default();
    assert!(stick.put("LARGE", &vec![1; MOST_BYTES / 2], 1));
    assert!(!stick.write("LARGE", u32::MAX, b"far", 1));
    assert!(!stick.write("LARGE", MOST_BYTES as u32, b"far", 1));
    assert!(stick.make_file("OTHER", 1));
    assert!(!stick.write("OTHER", 0, &vec![1; MOST_BYTES / 2 + 1], 1));
    assert!(stick.write("OTHER", 0, b"small", 1));
    assert_eq!(
        stick.read("OTHER", 3, u32::MAX).as_deref(),
        Some(&b"ll"[..])
    );
    assert_eq!(stick.read("NOTHING", 0, 1), None);
}
