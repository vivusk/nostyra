//! The save file and clock of the standard cores as one pair, interrupted at each step.

use super::*;

/// The pair as `checkpoint` takes it.
fn pair<'a>(regions: [Option<&'a [u8]>; 2]) -> Vec<SaveFile<'a>> {
    let files = TWO_BYTE_MARKER_FILES.iter().zip(regions);
    files
        .filter_map(|(name, bytes)| Some(SaveFile::new(name, bytes?)))
        .collect()
}

fn checkpoint(save: &Path, journal: &Path, regions: [Option<&[u8]>; 2]) -> io::Result<()> {
    super::checkpoint(save, journal, &pair(regions))
}

/// `step` gets the names of the steps of this pair.
fn checkpoint_with(
    save: &Path,
    journal: &Path,
    regions: [Option<&[u8]>; 2],
    step: &mut impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    checkpoint_steps(save, journal, &pair(regions), &mut |what, name| {
        step(match (what, name == SRAM_FILE_NAME) {
            ("backup", true) => "backup-save",
            ("backup", false) => "backup-rtc",
            ("write", true) => "save-write",
            ("write", false) => "rtc-write",
            (other, _) => other,
        })
    })
}

#[test]
fn interrupted_pair_keeps_resave_flag_until_next_successful_checkpoint() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    checkpoint(&save, &journal, [Some(b"old"), Some(b"clock")]).unwrap();
    let result = checkpoint_with(
        &save,
        &journal,
        [Some(b"new"), Some(b"new-clock")],
        &mut |step| {
            if step == "save-write" {
                Err(io::Error::other("interrupted"))
            } else {
                Ok(())
            }
        },
    );
    assert!(result.is_err());
    assert!(recover(&save, &journal).unwrap());
    assert!(needs_resave(&journal));
    assert!(!recover(&save, &journal).unwrap());
    assert!(needs_resave(&journal));
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"old");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"clock");
    checkpoint(&save, &journal, [Some(b"new"), Some(b"new-clock")]).unwrap();
    assert!(!needs_resave(&journal));
}

#[test]
fn committed_pair_recovers_after_exit_before_cloud_enqueue() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    checkpoint(&save, &journal, [Some(b"old"), Some(b"old-clock")]).unwrap();
    let result = checkpoint_with(
        &save,
        &journal,
        [Some(b"new"), Some(b"new-clock")],
        &mut |step| {
            if step == "marker-remove" {
                Err(io::Error::other("killed before enqueue"))
            } else {
                Ok(())
            }
        },
    );
    assert!(result.is_err());
    assert!(!recover(&save, &journal).unwrap());
    assert!(!journal.join("needs-resave").exists());
    assert!(!journal.join("committed").exists());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"new");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"new-clock");
}

#[test]
fn interruption_at_each_boundary_preserves_a_complete_pair_and_allows_retry() {
    for boundary in [
        "backup-save",
        "backup-rtc",
        "backup-sync",
        "marker-write",
        "marker-sync",
        "save-write",
        "rtc-write",
        "save-sync",
        "marker-remove",
        "commit-sync",
    ] {
        let root = tempfile::tempdir().unwrap();
        let save = root.path().join("save");
        let journal = root.path().join("journal");
        checkpoint(&save, &journal, [Some(b"old"), Some(b"old-clock")]).unwrap();
        let result = checkpoint_with(
            &save,
            &journal,
            [Some(b"new"), Some(b"new-clock")],
            &mut |step| {
                if step == boundary {
                    Err(io::Error::other("injected failure"))
                } else {
                    Ok(())
                }
            },
        );
        assert!(result.is_err(), "{boundary}");
        recover(&save, &journal).unwrap();
        let contents = (
            fs::read(save.join("save.srm")).unwrap(),
            fs::read(save.join("rtc.bin")).unwrap(),
        );
        let expected = if boundary == "marker-remove" || boundary == "commit-sync" {
            (b"new".as_slice(), b"new-clock".as_slice())
        } else {
            (b"old".as_slice(), b"old-clock".as_slice())
        };
        assert_eq!(
            (contents.0.as_slice(), contents.1.as_slice()),
            expected,
            "{boundary}"
        );
        checkpoint(&save, &journal, [Some(b"retry"), Some(b"retry-clock")]).unwrap();
        assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"retry");
        assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"retry-clock");
    }
}

#[test]
fn failed_temporary_file_creation_keeps_save_and_allows_retry() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    checkpoint(&save, &journal, [Some(b"old"), Some(b"old-clock")]).unwrap();
    let result = checkpoint_with(
        &save,
        &journal,
        [Some(b"new"), Some(b"new-clock")],
        &mut |step| {
            if step == "marker-sync" {
                fs::create_dir(save.join("save.srm.tmp"))?;
            }
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"old");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"old-clock");
    fs::remove_dir(save.join("save.srm.tmp")).unwrap();
    assert!(recover(&save, &journal).unwrap());
    checkpoint(&save, &journal, [Some(b"new"), Some(b"new-clock")]).unwrap();
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"new");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"new-clock");
}

#[test]
fn failed_second_atomic_write_recovers_previous_pair_then_retries() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    checkpoint(&save, &journal, [Some(b"old"), Some(b"old-clock")]).unwrap();
    let result = checkpoint_with(
        &save,
        &journal,
        [Some(b"new"), Some(b"new-clock")],
        &mut |step| {
            if step == "save-write" {
                fs::remove_file(save.join("rtc.bin"))?;
                fs::create_dir(save.join("rtc.bin"))?;
            }
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"new");
    fs::remove_dir(save.join("rtc.bin")).unwrap();
    assert!(recover(&save, &journal).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"old");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"old-clock");
    checkpoint(&save, &journal, [Some(b"new"), Some(b"new-clock")]).unwrap();
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"new-clock");
}

#[test]
fn interrupted_pair_restores_both_and_is_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    fs::create_dir_all(&save).unwrap();
    fs::create_dir_all(&journal).unwrap();
    fs::write(save.join("save.srm"), b"new").unwrap();
    fs::write(save.join("rtc.bin"), b"old-clock").unwrap();
    fs::write(journal.join("save.srm"), b"old").unwrap();
    fs::write(journal.join("rtc.bin"), b"old-clock").unwrap();
    fs::write(journal.join("pending"), [1, 1]).unwrap();
    assert!(recover(&save, &journal).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"old");
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"old-clock");
    assert!(!recover(&save, &journal).unwrap());
}

#[test]
fn restores_missing_and_preserves_committed_pair() {
    let root = tempfile::tempdir().unwrap();
    let save = root.path().join("save");
    let journal = root.path().join("journal");
    checkpoint(&save, &journal, [Some(b"one"), Some(b"clock")]).unwrap();
    assert!(!recover(&save, &journal).unwrap());
    assert_eq!(fs::read(save.join("save.srm")).unwrap(), b"one");
    fs::write(journal.join("pending"), [0, 1]).unwrap();
    fs::write(journal.join("rtc.bin"), b"old").unwrap();
    recover(&save, &journal).unwrap();
    assert!(!save.join("save.srm").exists());
    assert_eq!(fs::read(save.join("rtc.bin")).unwrap(), b"old");
}
