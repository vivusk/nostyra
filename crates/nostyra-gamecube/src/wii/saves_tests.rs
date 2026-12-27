use super::*;
use crate::wii::ios::Open;

const TITLE: u64 = 0x0001_0000_534D_4E45;

fn ios() -> Ios {
    let mut ios = Ios {
        title: TITLE,
        ..Ios::default()
    };
    ios.make_folders();
    ios
}

fn place(name: &str) -> String {
    format!("{}/{name}", data_folder(TITLE))
}

fn put(ios: &mut Ios, name: &str, data: &[u8]) {
    let rights = Rights {
        owner: 7,
        group: 0x3031,
        modes: [3, 1, 0],
        attributes: 2,
    };
    assert!(ios.nand.put(&place(name), rights, data).is_ok());
}

fn folder(name: &str) -> PathBuf {
    let name = format!("nostyra-wii-saves-{}-{name}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a temporary folder");
    folder
}

fn pass(saves: &mut Saves, ios: &Ios, fields: u32) {
    for _ in 0..fields {
        assert_eq!(saves.field_passed(ios), None);
    }
}

#[test]
fn a_save_comes_back_at_the_next_start() {
    let folder = folder("back");
    let (mut first, mut saves) = (ios(), Saves::default());
    assert_eq!(saves.attach(&mut first, &folder), None);
    pass(&mut saves, &first, 200);
    // Nothing was saved, so that there is no file.
    assert!(!folder.join(FILE).exists());
    put(&mut first, "game.sav", &[1; 70000]);
    put(&mut first, "more/x", &[]);
    pass(&mut saves, &first, SETTLED - 1);
    assert!(!folder.join(FILE).exists());
    pass(&mut saves, &first, 2);
    assert!(folder.join(FILE).exists());

    let (mut second, mut saves) = (ios(), Saves::default());
    assert_eq!(saves.attach(&mut second, &folder), None);
    let nodes = |ios: &Ios| {
        let nodes = ios.nand.within("/");
        let nodes = nodes.map(|(path, node)| (path.to_owned(), node.rights, node.data.clone()));
        nodes.collect::<Vec<_>>()
    };
    assert_eq!(nodes(&first), nodes(&second));
    // What a program deletes is gone.
    assert!(second.nand.remove(&place("more")).is_ok());
    assert_eq!(saves.finish(&second), None);
    let mut third = ios();
    Saves::default().attach(&mut third, &folder);
    assert_eq!(nodes(&second), nodes(&third));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn what_is_half_written_does_not_replace_a_save() {
    let folder = folder("half");
    let (mut ios, mut saves) = (ios(), Saves::default());
    saves.attach(&mut ios, &folder);
    put(&mut ios, "game.sav", &[1; 9]);
    saves.finish(&ios);
    let old = std::fs::read(folder.join(FILE)).expect("a save");
    let file = ios.hold(Open::File {
        path: place("game.sav"),
        position: 0,
        mode: 2,
    });
    put(&mut ios, "game.sav", &[2; 5]);
    pass(&mut saves, &ios, 3 * SETTLED);
    saves.finish(&ios);
    assert_eq!(std::fs::read(folder.join(FILE)).ok(), Some(old.clone()));
    // Closed, it counts.
    ios.release(file);
    pass(&mut saves, &ios, SETTLED);
    assert_ne!(std::fs::read(folder.join(FILE)).ok(), Some(old));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_save_that_could_not_be_written_is_tried_again() {
    let folder = folder("again");
    let (mut ios, mut saves) = (ios(), Saves::default());
    saves.attach(&mut ios, &folder);
    // A folder in the place of the file.
    std::fs::create_dir_all(folder.join(FILE).join("x")).expect("a folder");
    put(&mut ios, "game.sav", &[1; 9]);
    let problems = (0..LEFT_OPEN).filter_map(|_| saves.field_passed(&ios));
    assert_eq!(problems.count(), (LEFT_OPEN / SETTLED) as usize);
    std::fs::remove_dir_all(folder.join(FILE)).expect("no folder");
    assert_eq!(saves.finish(&ios), None);
    assert!(folder.join(FILE).is_file());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_damaged_file_stays_as_it_is() {
    let mut full = ios();
    put(&mut full, "game.sav", &[5; 40]);
    put(&mut full, "folder/other", &[6; 3]);
    let good = pack(&full.nand, TITLE);
    assert!(put_back(&mut ios(), &good));
    let folder = folder("damaged");
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 0x41;
        assert!(!put_back(&mut ios(), &bad), "{at}");
        assert!(!put_back(&mut ios(), &good[..at]), "{at}");
        if at % 16 != 0 {
            continue;
        }
        std::fs::write(folder.join(FILE), &bad).expect("a file");
        let (mut ios, mut saves) = (ios(), Saves::default());
        assert!(saves.attach(&mut ios, &folder).is_some());
        put(&mut ios, "game.sav", &[7; 40]);
        pass(&mut saves, &ios, 2 * SETTLED);
        saves.finish(&ios);
        assert_eq!(std::fs::read(folder.join(FILE)).ok(), Some(bad));
    }
    // Also with a right sum: names that lead nowhere, lengths beyond the end.
    for (at, value) in [
        (HEAD_BYTES, 0xF0),
        (HEAD_BYTES + 14, 0xF0),
        (HEAD_BYTES + ENTRY_BYTES, b'/'),
    ] {
        let mut bad = good[..good.len() - SUM_BYTES].to_vec();
        bad[at] = value;
        bad.extend(sum(&bad).to_le_bytes());
        assert!(!put_back(&mut ios(), &bad), "{at}");
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn saves_of_dolphin_are_copied_once() {
    let folder = folder("dolphin");
    let theirs = folder.join("User/Wii").join(&data_folder(TITLE)[1..]);
    std::fs::create_dir_all(theirs.join("inner")).expect("a folder");
    std::fs::write(theirs.join("a.sav"), [1, 2]).expect("a file");
    std::fs::write(theirs.join("inner/b"), [3]).expect("a file");
    let (mut ios, mut saves) = (ios(), Saves::default());
    let message = saves.attach(&mut ios, &folder);
    assert_eq!(message.as_deref(), Some("Saves copied from Dolphin: 2"));
    assert_eq!(ios.nand.file(&place("inner/b")), Some(&[3][..]));
    pass(&mut saves, &ios, SETTLED);
    std::fs::write(theirs.join("a.sav"), [9]).expect("a file");
    let (mut ios, mut saves) = (self::ios(), Saves::default());
    assert_eq!(saves.attach(&mut ios, &folder), None);
    assert_eq!(ios.nand.file(&place("a.sav")), Some(&[1, 2][..]));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn what_is_shown_is_what_the_file_gets() {
    let folder = folder("shown");
    let (mut first, mut saves) = (ios(), Saves::default());
    assert_eq!(saves.attach(&mut first, &folder), None);
    put(&mut first, "game.sav", &[1; 9]);
    let shown = saves.show(&first).to_vec();
    pass(&mut saves, &first, SETTLED + 1);
    let file = std::fs::read(folder.join(FILE)).expect("the file");
    assert_eq!(shown, file);
    // The same right after the next start.
    let (mut second, mut saves) = (ios(), Saves::default());
    assert_eq!(saves.attach(&mut second, &folder), None);
    assert_eq!(saves.show(&second), file);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_page_keeps_the_file_itself() {
    let (mut first, mut saves) = (ios(), Saves::default());
    assert!(saves.take_in(&mut first, &[]).is_ok());
    pass(&mut saves, &first, SETTLED);
    assert_eq!((saves.version(), saves.kept_files().len()), (0, 0));
    put(&mut first, "game.sav", &[1; 9]);
    pass(&mut saves, &first, SETTLED + 1);
    assert_eq!(saves.version(), 1);
    let (mut second, mut others) = (ios(), Saves::default());
    assert!(others.take_in(&mut second, &saves.kept_files()).is_ok());
    assert_eq!(second.nand.file(&place("game.sav")), Some(&[1; 9][..]));
    let bad = KeptFile {
        path: FILE,
        time: 0,
        bytes: &[1, 2, 3],
    };
    assert!(others.take_in(&mut second, &[bad]).is_err());
}
