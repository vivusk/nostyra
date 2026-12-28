//! Checkpoints of the files our cores use: other names, a mirror, file times, and the
//! markers they leave.

use super::*;
use system_catalog::{SaveRamMirror, NOSTYRA_LYNX, NOSTYRA_NES, NOSTYRA_SNES};

const MIRROR: &str = "content.eeprom256";
const OLD_MS: u64 = 1_700_000_000_000;

struct Folders {
    _root: tempfile::TempDir,
    save: std::path::PathBuf,
    journal: std::path::PathBuf,
}

fn folders() -> Folders {
    let root = tempfile::tempdir().unwrap();
    Folders {
        save: root.path().join("save"),
        journal: root.path().join("journal"),
        _root: root,
    }
}

/// Every file of `dir` with its contents and time.
fn listing(dir: &Path) -> Vec<(String, Vec<u8>, Option<u64>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(&path).unwrap(), modified_ms(&path))
        })
        .collect();
    files.sort();
    files
}

fn old_file<'a>(name: &'a str, bytes: &'a [u8], minute: u64) -> SaveFile<'a> {
    SaveFile {
        modified_ms: Some(OLD_MS + minute * 60_000),
        ..SaveFile::new(name, bytes)
    }
}

#[test]
fn mobile_checkpoint_restores_named_files_at_each_boundary() {
    // The mirror is older than save.srm; the clock did not exist yet.
    let sets: [(&[SaveFile<'_>], &[&str]); 6] = [
        (
            &[old_file("content.eeprom", b"old", 1)],
            &["content.eeprom"],
        ),
        (
            &[
                old_file("save.srm", b"old", 9),
                old_file(MIRROR, b"older", 1),
            ],
            &["save.srm", MIRROR],
        ),
        (
            &[old_file("save.srm", b"old", 9)],
            &["save.srm", "rtc.nostyra.bin"],
        ),
        // Memory card 2 of the PlayStation, and the first save on it.
        (
            &[
                old_file("save.srm", b"old", 9),
                old_file("pcsx-card2.mcd", b"older", 1),
            ],
            &["save.srm", "pcsx-card2.mcd"],
        ),
        (
            &[old_file("save.srm", b"old", 9)],
            &["save.srm", "pcsx-card2.mcd"],
        ),
        // Cards of two Dreamcast controllers, and the first save on the second one.
        (
            &[old_file("T1401N.A1.bin", b"old", 9)],
            &["T1401N.A1.bin", "T1401N.B1.bin"],
        ),
    ];
    for (old, written) in sets {
        let new: Vec<SaveFile<'_>> = written.iter().map(|&n| SaveFile::new(n, b"new")).collect();
        // Every step of an undisturbed checkpoint, then a crash after each of them.
        let mut steps = 0;
        let count = folders();
        checkpoint(&count.save, &count.journal, old).unwrap();
        checkpoint_steps(&count.save, &count.journal, &new, &mut |_, _| {
            steps += 1;
            Ok(())
        })
        .unwrap();
        for crash in 0..steps {
            let at = folders();
            checkpoint(&at.save, &at.journal, old).unwrap();
            let before = listing(&at.save);
            assert_eq!(before.len(), old.len());
            let (mut step, mut last) = (0, String::new());
            let result = checkpoint_steps(&at.save, &at.journal, &new, &mut |what, name| {
                last = format!("{what} {name}");
                step += 1;
                if step > crash {
                    Err(io::Error::other("killed"))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err());
            recover(&at.save, &at.journal).unwrap();
            let after = listing(&at.save);
            if last.starts_with("marker-remove") || last.starts_with("commit-sync") {
                assert_eq!(after.len(), written.len(), "{last}");
                assert!(after.iter().all(|(_, bytes, _)| bytes == b"new"), "{last}");
                assert!(!needs_resave(&at.journal), "{last}");
            } else {
                assert_eq!(after, before, "old files and times after {last}");
                assert!(needs_resave(&at.journal), "{last}");
            }
            assert!(!recover(&at.save, &at.journal).unwrap(), "done: {last}");
            checkpoint(&at.save, &at.journal, &new).unwrap();
            assert!(listing(&at.save)
                .iter()
                .all(|(_, bytes, _)| bytes == b"new"));
        }
    }
}

#[test]
fn mobile_checkpoint_reads_the_two_byte_marker() {
    for (marker, expected) in [
        ([1, 1], &[("rtc.bin", "old clock"), ("save.srm", "old")][..]),
        ([1, 0], &[("save.srm", "old")]),
        ([0, 0], &[]),
    ] {
        let at = folders();
        for (dir, save, clock) in [
            (&at.save, "new", "new clock"),
            (&at.journal, "old", "old clock"),
        ] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("save.srm"), save).unwrap();
            fs::write(dir.join("rtc.bin"), clock).unwrap();
        }
        fs::write(at.journal.join("pending"), marker).unwrap();
        assert!(recover(&at.save, &at.journal).unwrap());
        let files = listing(&at.save);
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(name, bytes, _)| (name.as_str(), std::str::from_utf8(bytes).unwrap()))
            .collect();
        assert_eq!(files, expected, "{marker:?}");
        assert!(needs_resave(&at.journal));
    }
}

#[test]
fn mobile_checkpoint_rejects_unknown_names() {
    let entry = |name: &str| {
        serde_json::json!([
            { "name": "save.srm", "existed": true, "modified_ms": null },
            { "name": name, "existed": false, "modified_ms": null },
        ])
        .to_string()
        .into_bytes()
    };
    let mut markers: Vec<Vec<u8>> = [
        "",
        "slot1.state",
        "../save.srm",
        "../x.eeprom256",
        "/tmp/x.eeprom256",
        "a\\x.eeprom128",
        "C:x.eeprom128",
        ".eeprom256",
        "._x.eeprom256",
        "x.eeprom512",
        "x.eeprom256.before-import-older",
        "needs-resave",
    ]
    .map(entry)
    .into();
    markers.extend([vec![2, 0], vec![1], vec![], b"[1]".to_vec(), b"{}".to_vec()]);
    for marker in markers {
        let at = folders();
        checkpoint(&at.save, &at.journal, &[SaveFile::new("save.srm", b"now")]).unwrap();
        fs::write(at.journal.join("save.srm"), b"old").unwrap();
        fs::write(at.journal.join("pending"), &marker).unwrap();
        let (save, journal) = (listing(&at.save), listing(&at.journal));
        let shown = String::from_utf8_lossy(&marker).into_owned();
        let error = recover(&at.save, &at.journal).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData, "{shown}");
        assert_eq!(listing(&at.save), save, "{shown}");
        assert_eq!(listing(&at.journal), journal, "{shown}");
    }
    let at = folders();
    let error = checkpoint(&at.save, &at.journal, &[SaveFile::new("../x", b"1")]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(!at.save.exists() && !at.journal.exists(), "nothing written");
}

/// A journal without one of its copies is an error that leaves the saves alone.
#[test]
fn mobile_checkpoint_needs_every_copy_of_the_marker() {
    let at = folders();
    let files = [
        SaveFile::new("save.srm", b"now"),
        SaveFile::new(MIRROR, b"now"),
    ];
    checkpoint(&at.save, &at.journal, &files).unwrap();
    let marker = r#"[{"name":"save.srm","existed":true,"modified_ms":1},
        {"name":"content.eeprom256","existed":true,"modified_ms":1}]"#;
    fs::write(at.journal.join("save.srm"), b"old").unwrap();
    fs::write(at.journal.join("pending"), marker).unwrap();
    let before = listing(&at.save);
    assert!(recover(&at.save, &at.journal).is_err());
    assert_eq!(listing(&at.save), before);
}

#[test]
fn mobile_checkpoint_knows_the_file_names_of_every_core() {
    check_name(NOSTYRA_LYNX.save_ram_file.unwrap()).unwrap();
    check_name(NOSTYRA_SNES.rtc_file.unwrap()).unwrap();
    let on_phones = |core: &&&system_catalog::CoreSpec| {
        let mut systems = core.systems.iter();
        systems.any(|system| system_catalog::plays_on_android(system))
    };
    for core in system_catalog::CORES.iter().filter(on_phones) {
        let other = core.other_visible_save_file.map(|(_, name)| name);
        let visible = core.visible_save_file;
        let names = [core.save_ram_file, core.rtc_file, visible, other];
        for name in names.into_iter().flatten() {
            check_name(name).unwrap();
        }
        if let Some(SaveRamMirror::SizedSuffix { sizes, prefix, .. }) = core.save_ram_mirror {
            for size in sizes {
                assert!(is_mirror_name(&format!("Game.{prefix}{size}")));
            }
        }
    }
    assert!(NOSTYRA_NES.save_ram_mirror.is_some());
}

#[test]
fn mobile_needs_resave_is_kept_while_a_checkpoint_is_unfinished() {
    for (unfinished, cleared) in [
        (None, true),
        (Some("pending"), false),
        (Some("committed"), false),
    ] {
        let at = folders();
        fs::create_dir_all(&at.journal).unwrap();
        fs::write(at.journal.join("needs-resave"), b"1").unwrap();
        if let Some(name) = unfinished {
            fs::write(at.journal.join(name), b"1").unwrap();
        }
        clear_needs_resave(&at.journal).unwrap();
        assert_eq!(!needs_resave(&at.journal), cleared, "{unfinished:?}");
    }
    clear_needs_resave(Path::new("no-such-folder")).unwrap();
}
