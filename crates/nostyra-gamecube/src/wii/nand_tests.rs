use super::*;

fn put(nand: &mut Nand, path: &str, data: &[u8]) {
    assert!(nand.put(path, Rights::ALL, data).is_ok(), "{path}");
}

#[test]
fn folders_hold_files_and_move_with_them() {
    let mut nand = Nand::default();
    put(&mut nand, "/title/00010000/data/a.bin", &[1; 0x4001]);
    put(&mut nand, "/title/00010000/data/b.bin", &[2]);
    put(&mut nand, "/title/00010000/database", &[3]);
    assert_eq!(nand.list("/title").ok(), Some(vec!["00010000"]));
    assert_eq!(
        nand.list("/title/00010000/data").ok(),
        Some(vec!["a.bin", "b.bin"])
    );
    assert_eq!(nand.usage("/title/00010000/data"), [3, 3]);
    assert!(nand.rename("/title/00010000/data", "/tmp/data").is_err());
    assert!(nand.make("/tmp", Rights::default(), true).is_ok());
    assert!(nand.rename("/title/00010000/data", "/tmp/data").is_ok());
    assert_eq!(nand.file("/tmp/data/b.bin"), Some(&[2][..]));
    assert_eq!(nand.list("/title/00010000").ok(), Some(vec!["database"]));
    assert!(nand.write("/tmp/data/b.bin", 3, &[9]).is_ok());
    assert_eq!(nand.file("/tmp/data/b.bin"), Some(&[2, 0, 0, 9][..]));
    assert!(nand.remove("/tmp").is_ok());
    assert!(nand.get("/tmp/data/b.bin").is_none());
    assert_eq!((nand.blocks, nand.usage("/")[0]), (1, 1));
}

#[test]
fn strange_names_are_refused() {
    let mut nand = Nand::default();
    for path in [
        "",
        "a",
        "/",
        "//",
        "/a/",
        "/thirteen-long",
        "/no/folder",
        "/\u{e9}",
        "/\n",
    ] {
        let made = nand.make(path, Rights::default(), false);
        assert!(made.is_err(), "{path}");
    }
    assert!(nand.remove("/").is_err());
    assert!(nand.make("/a", Rights::default(), true).is_ok());
    assert!(nand.rename("/a", "/a/b").is_err());
}

#[test]
fn nothing_gets_a_path_that_is_too_long_by_moving() {
    let mut nand = Nand::default();
    let name = "/twelve-long";
    put(&mut nand, &format!("/a/b{}", name.repeat(4)), &[1]);
    nand.make_all(&name.repeat(2));
    let there = nand.usage("/");
    // The folder itself would fit, what is in it would not.
    let moved = nand.rename("/a", &format!("{}/c", name.repeat(2)));
    assert!(matches!(moved, Err(Trouble::Invalid)));
    assert_eq!(nand.usage("/"), there);
    let deep = |count: usize| "/d".repeat(count);
    nand.make_all(&deep(9));
    assert!(nand.get(&deep(9)).is_some());
    let more = nand.make(&deep(10), Rights::ALL, true);
    assert!(matches!(more, Err(Trouble::TooDeep)));
    assert!(matches!(nand.rename("/a", "/d/a"), Ok(())));
    assert!(nand.rename("/d", "/e").is_ok());
    assert!(matches!(
        nand.rename("/e", "/a-folder/e"),
        Err(Trouble::NotThere)
    ));
}

#[test]
fn the_memory_can_be_full() {
    let mut nand = Nand::default();
    put(&mut nand, "/a", &[0]);
    let limit = BLOCKS as usize * BLOCK_BYTES;
    let far = nand.write("/a", limit, &[1]);
    assert!(matches!(far, Err(Trouble::NoBlocks)));
    let far = nand.write("/a", usize::MAX, &[1, 2]);
    assert!(matches!(far, Err(Trouble::NoBlocks)));
    assert_eq!(nand.file("/a"), Some(&[0][..]));
    // Without so much memory: as if another file had nearly everything.
    nand.blocks += BLOCKS - 2;
    put(&mut nand, "/b", &[0; BLOCK_BYTES]);
    let more = nand.write("/b", BLOCK_BYTES, &[1]);
    assert!(matches!(more, Err(Trouble::NoBlocks)));
    assert!(nand.write("/a", 0, &[1; 9]).is_ok());

    let mut nand = Nand::default();
    let made = (0..).take_while(|i| nand.make(&format!("/{i}"), Rights::ALL, true).is_ok());
    assert_eq!(made.count(), NAMES as usize - 1);
    let more = nand.make("/more", Rights::ALL, false);
    assert!(matches!(more, Err(Trouble::NoNames)));
}
