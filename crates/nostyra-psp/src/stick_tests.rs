//! The memory stick in a folder of the computer.

use super::*;

/// A new folder of its own for each test, which goes away with it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let name = format!("nostyra-psp-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).expect("there is a place for tests");
        Self(folder)
    }

    fn stick(&self) -> Stick {
        let mut stick = Stick::default();
        stick.attach(&self.0, 0);
        stick
    }

    /// All files, with what they hold.
    fn content(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).expect("it is there").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.strip_prefix(&self.0).expect("it is in there");
                    let parts = name.iter().map(|part| part.to_string_lossy());
                    let name = parts.collect::<Vec<_>>().join("/");
                    let bytes = fs::read(&path).expect("it can be read");
                    found.push((name, String::from_utf8_lossy(&bytes).into_owned()));
                }
            }
        }
        found.sort();
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Stick {
    fn put_one(&mut self, name: &str, bytes: &[u8], time: u64) -> Result<(), String> {
        self.put(vec![(name.to_owned(), bytes.to_vec())], time)
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(name, bytes): &(&str, &str)| ((*name).to_owned(), (*bytes).to_owned());
    list.iter().map(owned).collect()
}

#[test]
fn files_are_there_the_next_time() {
    let folder = Folder::new("next");
    let name = "PSP/SAVEDATA/TEST00001DATA0/Data.bin";
    let mut stick = folder.stick();
    assert_eq!(stick.put_one(name, b"one", 5), Ok(()));
    assert!(stick.write(name, 5, b"two", 6));
    assert_eq!(folder.content(), []);
    assert_eq!(stick.flush(), Ok(()));
    assert_eq!(folder.content(), pairs(&[(name, "one")]));
    assert!(stick.commit(name));
    assert_eq!(stick.flush(), Ok(()));
    assert_eq!(folder.content(), pairs(&[(name, "one\0\0two")]));

    let mut again = folder.stick();
    let other = "psp/savedata/test00001data0/DATA.BIN";
    assert_eq!(again.size(other), 8);
    assert_eq!(again.read(other, 2, 4).as_deref(), Some(&b"e\0\0t"[..]));
    let list = again.list("PSP/savedata");
    assert_eq!(list.len(), 1);
    assert!(list[0].is_directory && list[0].name == "TEST00001DATA0");
    // It keeps the name that it has, also if it was deleted in between.
    assert_eq!(again.put_one(other, b"new", 7), Ok(()));
    drop(again);
    assert_eq!(folder.content(), pairs(&[(name, "new")]));
    let mut again = folder.stick();
    assert!(again.remove(name));
    assert_eq!(again.put_one(other, b"newer", 7), Ok(()));
    drop(again);
    assert_eq!(folder.content(), pairs(&[(name, "newer")]));

    let mut last = folder.stick();
    assert!(!last.remove_directory("PSP/SAVEDATA/TEST00001DATA0"));
    assert!(last.remove(name));
    assert!(last.remove_directory("PSP/SAVEDATA/TEST00001DATA0"));
    assert_eq!(last.flush(), Ok(()));
    assert_eq!(folder.content(), []);
    assert_eq!(folder.stick().list("PSP/SAVEDATA"), []);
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
        "a\0b",
        "",
        &long,
    ] {
        assert!(stick.put_one(name, b"no", 1).is_err(), "{name:?}");
        assert!(stick.begin(name, 1).is_err(), "{name:?}");
    }
    assert!(stick.make_directory("a/../b", 1).is_err());
    assert_eq!(stick.flush(), Ok(()));
    assert_eq!(folder.content(), []);
}

#[test]
fn an_old_file_stays_if_the_new_one_cannot_be_written() {
    let folder = Folder::new("fails");
    let mut stick = folder.stick();
    let both = |what: &str| {
        let file = |name: &str| (format!("A/{name}"), format!("{what} {name}").into_bytes());
        vec![file("ONE"), file("TWO")]
    };
    assert_eq!(stick.put(both("old"), 1), Ok(()));
    assert_eq!(stick.flush(), Ok(()));
    let expected = folder.content();
    // The second one cannot be made, because something else has its place.
    let blocked = folder.0.join(format!("A/TWO{UNFINISHED}"));
    fs::create_dir(&blocked).expect("there is room");
    assert_eq!(stick.put(both("new"), 2), Ok(()));
    assert!(stick.flush().is_err());
    assert_eq!(folder.content(), expected);
    // Nothing is lost: it works later.
    fs::remove_dir(&blocked).expect("it is empty");
    assert_eq!(stick.flush(), Ok(()));
    let expected = pairs(&[("A/ONE", "new ONE"), ("A/TWO", "new TWO")]);
    assert_eq!(folder.content(), expected);
}

/// As it is after a stop at any place of a flush.
#[test]
fn an_interrupted_flush_is_finished_or_forgotten() {
    let folder = Folder::new("stops");
    let write = |name: &str, bytes: &str| {
        fs::create_dir_all(folder.0.join("A")).expect("there is room");
        fs::write(folder.0.join(name), bytes).expect("it can be written");
    };
    let new = pairs(&[("A/ONE", "new"), ("A/TWO", "new")]);
    let old = pairs(&[("A/ONE", "old"), ("A/TWO", "old")]);
    for (one, list, expected) in [
        // Before the list, and with half of it.
        ("old", None, &old),
        ("old", Some("A/ONE\nA/T"), &old),
        // Before the first file has moved, and after it.
        ("old", Some("A/ONE\nA/TWO\nend"), &new),
        ("new", Some("A/ONE\nA/TWO\nend"), &new),
    ] {
        write("A/ONE", one);
        write("A/TWO", "old");
        if one == "old" {
            write(&format!("A/ONE{UNFINISHED}"), "new");
        }
        write(&format!("A/TWO{UNFINISHED}"), "new");
        if let Some(list) = list {
            write(COMPLETE, list);
        }
        let _ = folder.stick();
        assert_eq!(&folder.content(), expected, "{list:?}");
    }
    // A list from somebody else leads nowhere.
    write("A/TWO.nostyra.tmp", "new");
    write(COMPLETE, "../A/TWO\nA/../A/TWO\n/A/TWO\nend");
    let _ = folder.stick();
    assert_eq!(folder.content(), new);
}

#[test]
fn an_interrupted_flush_waits_until_it_can_be_finished() {
    let folder = Folder::new("waits");
    let write = |name: &str, bytes: &str| {
        fs::write(folder.0.join(name), bytes).expect("it can be written");
    };
    write(&format!("ONE{UNFINISHED}"), "new");
    write(&format!("TWO{UNFINISHED}"), "new");
    write(COMPLETE, "ONE\nTWO\nend");
    let blocked = folder.0.join("TWO");
    fs::create_dir(&blocked).expect("there is room");
    let mut stick = folder.stick();
    assert!(stick.notice.take().is_some_and(|text| text.contains("TWO")));
    // Other files go on.
    for (name, bytes) in [("THREE", b"3"), ("FOUR", b"4"), ("ONE", b"1")] {
        assert_eq!(stick.put_one(name, bytes, 1), Ok(()));
    }
    assert_eq!(stick.flush(), Ok(()));
    assert!(stick.notice.take().is_some_and(|text| text.contains("TWO")));
    let left = format!("TWO{UNFINISHED}");
    let expected = [
        ("FOUR", "4"),
        ("ONE", "1"),
        ("THREE", "3"),
        (&left, "new"),
        (COMPLETE, "TWO\nend"),
    ];
    assert_eq!(folder.content(), pairs(&expected));
    fs::remove_dir(&blocked).expect("it is empty");
    assert_eq!(stick.flush(), Ok(()));
    assert_eq!(stick.notice, None);
    let expected = [("FOUR", "4"), ("ONE", "1"), ("THREE", "3"), ("TWO", "new")];
    assert_eq!(folder.content(), pairs(&expected));
    // The program sees it now.
    assert_eq!(stick.read_all("TWO").as_deref(), Some(&b"new"[..]));

    // A list that is there but cannot be read.
    write(&left, "newer");
    fs::create_dir(folder.0.join(COMPLETE)).expect("there is room");
    assert!(folder.stick().notice.is_some());
    assert!(folder.0.join(&left).is_file());
}

/// What a flush leaves that was stopped when its list was there.
#[cfg(unix)]
fn interrupt(folder: &Folder, files: &[(&str, &str)]) {
    for (name, bytes) in files {
        let name = folder.0.join(format!("{name}{UNFINISHED}"));
        fs::write(name, bytes).expect("there is room");
    }
    let names = files.iter().map(|(name, _)| *name);
    write_list(&folder.0, names).expect("there is room");
}

/// Whether files of a directory can have other names.
#[cfg(unix)]
fn allow(folder: &Folder, is_allowed: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::Permissions::from_mode(if is_allowed { 0o755 } else { 0o555 });
    fs::set_permissions(folder.0.join("S"), mode).expect("it is ours");
}

#[cfg(unix)]
#[test]
fn files_that_wait_are_known_when_they_have_moved() {
    let folder = Folder::new("moves");
    let mut stick = folder.stick();
    for name in ["S/ONE", "S/TWO", "S/FOUR"] {
        assert_eq!(stick.put_one(name, b"old", 1), Ok(()));
    }
    drop(stick);
    let names = ["S/ONE", "S/TWO", "S/THREE", "S/FOUR"];
    interrupt(&folder, &names.map(|name| (name, "newer")));
    allow(&folder, false);
    let mut stick = folder.stick();
    assert_eq!(stick.read_all("S/ONE").as_deref(), Some(&b"old"[..]));
    assert_eq!(stick.put_one("S/TWO", b"newest", 1), Ok(()));
    // The complete one must not be written over while it waits.
    assert!(stick
        .flush()
        .is_err_and(|text| text.contains("S/FOUR") || text.contains("S/TWO")));
    assert!(stick.remove("S/FOUR"));
    allow(&folder, true);
    assert_eq!(stick.flush(), Ok(()));
    for (name, bytes) in [
        ("S/ONE", "newer"),
        ("S/THREE", "newer"),
        ("s/two", "newest"),
    ] {
        assert_eq!(stick.size(name) as usize, bytes.len());
        assert_eq!(stick.read_all(name).as_deref(), Some(bytes.as_bytes()));
    }
    assert!(!stick.is_file("S/FOUR"));
    let expected = [
        ("S/ONE", "newer"),
        ("S/THREE", "newer"),
        ("S/TWO", "newest"),
    ];
    assert_eq!(folder.content(), pairs(&expected));
    assert_eq!(stick.put_one("S/THREE", b"last", 1), Ok(()));
    assert_eq!(stick.flush(), Ok(()));
}

/// Another program has saved after the interruption.
#[cfg(unix)]
#[test]
fn a_newer_save_is_not_written_over() {
    let folder = Folder::new("newer");
    for name in ["S", "T"] {
        fs::create_dir(folder.0.join(name)).expect("there is room");
    }
    let write = |name: &str, bytes: &str, seconds: u64| {
        let place = folder.0.join(name);
        fs::write(&place, bytes).expect("there is room");
        let file = fs::File::options().write(true).open(place);
        let time = UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        let done = file.and_then(|file| file.set_modified(time));
        done.expect("it is ours");
    };
    // The first one had been moved already. In the other directory nobody has saved.
    interrupt(
        &folder,
        &["S/TWO", "S/THREE", "T/ONE"].map(|name| (name, "ours")),
    );
    write("S/ONE", "ours", 900);
    write("T/ONE", "old", 800);
    write(COMPLETE, "S/ONE\nS/TWO\nS/THREE\nT/ONE\nend", 1000);
    write("S/TWO", "theirs", 1100);
    let stick = folder.stick();
    let notice = stick.notice.clone().expect("the player has to know");
    assert!(notice.contains("S/TWO"), "{notice}");
    let expected = [("S/ONE", "ours"), ("S/TWO", "theirs"), ("T/ONE", "ours")];
    assert_eq!(folder.content(), pairs(&expected));
}

#[cfg(unix)]
#[test]
fn what_is_deleted_does_not_wait() {
    let folder = Folder::new("gone");
    let mut stick = folder.stick();
    assert_eq!(stick.put_one("S/ONE", b"old", 1), Ok(()));
    drop(stick);
    interrupt(&folder, &[("S/ONE", "newer")]);
    let place = folder.0.join("S/ONE");
    fs::remove_file(&place).expect("it is there");
    let mut stick = folder.stick();
    assert_eq!(stick.read_all("S/ONE").as_deref(), Some(&b"newer"[..]));
    // Something is in the way now.
    interrupt(&folder, &[("S/ONE", "newest")]);
    fs::remove_file(&place).expect("it is there");
    fs::create_dir(&place).expect("there is room");
    assert!(stick.remove("S/ONE"));
    assert_eq!(stick.flush(), Ok(()));
    fs::remove_dir(&place).expect("it is empty");
    assert_eq!(folder.content(), []);
    assert_eq!(stick.flush(), Ok(()));
    assert_eq!(folder.content(), []);
}

/// The files of a new save are complete, but one of them cannot take its place at once.
#[cfg(unix)]
#[test]
fn one_refusal_does_not_stop_later_saves() {
    let folder = Folder::new("refused");
    let both = |what: &str| {
        let file = |name: &str| (name.to_owned(), what.as_bytes().to_vec());
        vec![file("S/ONE"), file("S/TWO")]
    };
    let mut is_refused = false;
    // Somebody holds the directory right when the list is there. That needs some luck.
    for _ in 0..200 {
        let _ = fs::remove_dir_all(folder.0.join("S"));
        let _ = fs::remove_file(folder.0.join(COMPLETE));
        fs::create_dir(folder.0.join("S")).expect("there is room");
        let mut stick = folder.stick();
        assert_eq!(stick.put(both("first"), 1), Ok(()));
        let list = folder.0.join(COMPLETE);
        let is_over = std::sync::atomic::AtomicBool::new(false);
        let order = std::sync::atomic::Ordering::SeqCst;
        let done = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !list.exists() && !is_over.load(order) {
                    std::hint::spin_loop();
                }
                allow(&folder, false);
            });
            let done = stick.flush();
            is_over.store(true, order);
            done
        });
        allow(&folder, true);
        if done.is_ok() || !list.exists() {
            continue;
        }
        is_refused = true;
        for what in ["second", "third"] {
            assert_eq!(stick.put(both(what), 2), Ok(()));
            assert_eq!(stick.flush(), Ok(()));
            let expected = pairs(&[("S/ONE", what), ("S/TWO", what)]);
            assert_eq!(folder.content(), expected);
        }
        break;
    }
    if !is_refused {
        println!("nothing was refused");
    }
}

#[test]
fn what_the_stick_does_not_know_is_not_touched() {
    let folder = Folder::new("unknown");
    let deep = "1/2/3/4/5/6/7/8/9/DEEP";
    fs::create_dir_all(folder.0.join(deep)).expect("there is room");
    for name in ["slot1.state", "1/2/3/4/5/6/7/8/9/DEEP/X"] {
        fs::write(folder.0.join(name), "own").expect("it can be written");
    }
    let mut stick = folder.stick();
    assert_eq!(stick.used(1), 0);
    assert_eq!(stick.list("").len(), 1);
    for name in ["slot1.state", "SLOT1.STATE", "1/2/3/4/5/6/7/8/9/DEEP/X"] {
        assert!(!stick.remove(name) && stick.begin(name, 1).is_err());
    }
    // It has come after the stick was looked at.
    fs::write(folder.0.join("LATER"), "own").expect("it can be written");
    assert!(stick.put_one("LATER", b"new", 1).is_err());
    assert_eq!(stick.put_one("SOON", b"new", 1), Ok(()));
    fs::write(folder.0.join("SOON"), "own").expect("it can be written");
    assert!(stick.flush().is_err());
    drop(stick);
    assert!(folder.content().iter().all(|(_, bytes)| bytes == "own"));
}

#[cfg(unix)]
#[test]
fn links_lead_nowhere() {
    let [folder, other] = ["link", "target"].map(Folder::new);
    let mut stick = other.stick();
    assert_eq!(stick.put_one("SAVES/DATA", b"precious", 1), Ok(()));
    drop(stick);
    let link = |from: &str, to: &str| {
        std::os::unix::fs::symlink(other.0.join(from), folder.0.join(to)).expect("it is possible");
    };
    link("SAVES", "SAVES");
    link("SAVES/DATA", "FILE");
    let mut stick = folder.stick();
    for name in ["SAVES/DATA", "SAVES/NEW", "FILE"] {
        assert!(stick.put_one(name, b"new", 1).is_err(), "{name}");
    }
    assert!(stick.make_directory("SAVES/MORE", 1).is_err());
    drop(stick);
    assert_eq!(other.content(), pairs(&[("SAVES/DATA", "precious")]));
}

#[test]
fn names_from_the_computer_are_kept() {
    let folder = Folder::new("others");
    fs::write(folder.0.join("50%é.DAT"), "own").expect("it can be written");
    let mut stick = folder.stick();
    let name = escape("50%é.DAT".as_bytes());
    assert_eq!(stick.list("")[0].name, name);
    assert_eq!(stick.read_all(&name).as_deref(), Some(&b"own"[..]));
    assert_eq!(stick.put_one(&name, b"new", 1), Ok(()));
    drop(stick);
    let content = folder.content();
    assert_eq!((content.len(), &*content[0].1), (1, "new"));
}

#[test]
fn a_stick_has_an_end() {
    let mut stick = Stick::default();
    let half = vec![1; MOST_BYTES / 2];
    assert_eq!(stick.put_one("LARGE", &half, 1), Ok(()));
    assert!(!stick.write("LARGE", u32::MAX, b"far", 1));
    // What did not fit leaves the old one.
    assert!(!stick.write("LARGE", 0, b"small", 1));
    assert!(!stick.commit("LARGE"));
    assert_eq!(stick.size("LARGE") as usize, half.len());
    assert_eq!(stick.begin("OTHER", 1), Ok(()));
    assert!(!stick.write("OTHER", 0, &vec![1; MOST_BYTES / 2 + 1], 1));
    assert!(!stick.commit("OTHER") && !stick.is_file("OTHER"));
    assert!(stick
        .put_one("OTHER", &vec![1; MOST_BYTES / 2 + 1], 1)
        .is_err());
    assert!(!stick.is_file("OTHER"));
    assert_eq!(stick.put_one("OTHER", b"small", 1), Ok(()));
    assert_eq!(
        stick.read("OTHER", 3, u32::MAX).as_deref(),
        Some(&b"ll"[..])
    );
    assert_eq!(stick.read("NOTHING", 0, 1), None);
}
