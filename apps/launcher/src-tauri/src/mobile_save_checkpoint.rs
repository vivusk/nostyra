//! Transactional local checkpoint for cartridge memory and clock.
//!
//! The journal belongs outside the synchronized game directory. A marker is made
//! durable only after both old versions are preserved; recovery is idempotent.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use config_layers::write_atomically;

const FILES: [&str; 2] = [ipc_protocol::SRAM_FILE_NAME, ipc_protocol::RTC_FILE_NAME];

pub fn needs_resave(journal_dir: &Path) -> bool {
    journal_dir.join("needs-resave").exists()
}

/// Persist directory entries before advancing the checkpoint or account journal.
pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::File::open(path)?.sync_all()
    }
    // Windows host tests cannot flush a directory. Still check it is accessible.
    #[cfg(windows)]
    {
        fs::read_dir(path).map(drop)
    }
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Restores a checkpoint interrupted before its commit marker was removed.
/// Call before loading a core or starting a cloud sync for this game.
pub fn recover(save_dir: &Path, journal_dir: &Path) -> io::Result<bool> {
    if journal_dir.join("committed").exists() {
        for name in ["pending", "needs-resave", "committed"] {
            match fs::remove_file(journal_dir.join(name)) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            sync_dir(journal_dir)?;
        }
        return Ok(false);
    }
    let marker = journal_dir.join("pending");
    let flags = match read_optional(&marker)? {
        None => return Ok(false),
        Some(flags) if flags.len() == FILES.len() && flags.iter().all(|b| *b <= 1) => flags,
        Some(_) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid save checkpoint marker",
            ))
        }
    };
    write_atomically(&journal_dir.join("needs-resave"), b"1")?;
    sync_dir(journal_dir)?;
    fs::create_dir_all(save_dir)?;
    for (index, name) in FILES.iter().enumerate() {
        let target = save_dir.join(name);
        if flags[index] == 1 {
            let old = fs::read(journal_dir.join(name))?;
            write_atomically(&target, &old)?;
        } else if let Err(error) = fs::remove_file(target) {
            if error.kind() != ErrorKind::NotFound {
                return Err(error);
            }
        }
    }
    sync_dir(save_dir)?;
    fs::remove_file(marker)?;
    sync_dir(journal_dir)?;
    Ok(true)
}

/// Replaces only the provided regions. The previous pair survives an interrupted write.
/// The caller serializes access and retries if an error is returned.
pub fn checkpoint(
    save_dir: &Path,
    journal_dir: &Path,
    regions: [Option<&[u8]>; 2],
) -> io::Result<()> {
    checkpoint_inner(save_dir, journal_dir, regions, false, &mut |_| Ok(()))
}

pub fn replace_pair(
    save_dir: &Path,
    journal_dir: &Path,
    regions: [Option<&[u8]>; 2],
) -> io::Result<()> {
    checkpoint_inner(save_dir, journal_dir, regions, true, &mut |_| Ok(()))
}

#[cfg(test)]
fn checkpoint_with(
    save_dir: &Path,
    journal_dir: &Path,
    regions: [Option<&[u8]>; 2],
    step: &mut impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    checkpoint_inner(save_dir, journal_dir, regions, false, step)
}

fn checkpoint_inner(
    save_dir: &Path,
    journal_dir: &Path,
    regions: [Option<&[u8]>; 2],
    remove_missing: bool,
    step: &mut impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir_all(save_dir)?;
    fs::create_dir_all(journal_dir)?;
    recover(save_dir, journal_dir)?;
    write_atomically(&journal_dir.join("needs-resave"), b"1")?;
    sync_dir(journal_dir)?;
    let mut flags = [0u8; 2];
    for (index, name) in FILES.iter().enumerate() {
        if let Some(bytes) = read_optional(&save_dir.join(name))? {
            write_atomically(&journal_dir.join(name), &bytes)?;
            step(if index == 0 {
                "backup-save"
            } else {
                "backup-rtc"
            })?;
            flags[index] = 1;
        }
    }
    sync_dir(journal_dir)?;
    step("backup-sync")?;
    write_atomically(&journal_dir.join("pending"), &flags)?;
    step("marker-write")?;
    sync_dir(journal_dir)?;
    step("marker-sync")?;
    for (index, name) in FILES.iter().enumerate() {
        if let Some(bytes) = regions[index] {
            write_atomically(&save_dir.join(name), bytes)?;
            step(if index == 0 {
                "save-write"
            } else {
                "rtc-write"
            })?;
        } else if remove_missing {
            match fs::remove_file(save_dir.join(name)) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    sync_dir(save_dir)?;
    step("save-sync")?;
    write_atomically(&journal_dir.join("committed"), b"1")?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("pending"))?;
    step("marker-remove")?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("needs-resave"))?;
    sync_dir(journal_dir)?;
    fs::remove_file(journal_dir.join("committed"))?;
    sync_dir(journal_dir)?;
    step("commit-sync")
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
