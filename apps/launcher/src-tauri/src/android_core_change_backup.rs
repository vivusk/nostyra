//! Preserve ambiguous Mega Drive SRAM once, outside the cloud file set.
use config_layers::write_atomically;
use std::{fs, io, path::Path};

const BACKUP: &str = "save.srm.before-import-blastem";
#[cfg(target_os = "android")]
pub const NOTICE: &str = "Saves made with the earlier Android beta core may not load. A backup was kept next to the save.";

pub fn preserve(save: &Path, journal: &Path, account: &str) -> io::Result<bool> {
    // The active save and checkpoint are shared across Drive owners, but their
    // migration history must follow each owner's restored SRAM independently.
    let suffix = if account == "local" {
        String::new()
    } else {
        format!("-{account}")
    };
    let marker = journal.join(format!("core-change-checked{suffix}"));
    if marker.try_exists()? {
        return Ok(false);
    }
    crate::android_save_checkpoint::recover(save, journal)?;
    let source = save.join(ipc_protocol::SRAM_FILE_NAME);
    let present = source.try_exists()?;
    let backup = save.join(format!("{BACKUP}{suffix}"));
    if present && !backup.try_exists()? {
        write_atomically(&backup, &fs::read(source)?)?;
    }
    fs::create_dir_all(journal)?;
    write_atomically(&marker, b"1")?;
    Ok(present)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_original_only_once() {
        let root = tempfile::tempdir().unwrap();
        let save = root.path();
        let journal = save.join("journal");
        let source = save.join(ipc_protocol::SRAM_FILE_NAME);
        fs::write(&source, [0xff, 0xa5]).unwrap();
        assert!(preserve(save, &journal, "local").unwrap());
        assert_eq!(fs::read(&source).unwrap(), [0xff, 0xa5]);
        fs::write(source, [1]).unwrap();
        assert!(!preserve(save, &journal, "local").unwrap());
        assert_eq!(fs::read(save.join(BACKUP)).unwrap(), [0xff, 0xa5]);
    }

    #[test]
    fn switching_drive_owners_preserves_each_restored_save_once() {
        for first_has_save in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let save = root.path();
            let journal = save.join("journal");
            let source = save.join(ipc_protocol::SRAM_FILE_NAME);
            if first_has_save {
                fs::write(&source, [1]).unwrap();
            }
            assert_eq!(preserve(save, &journal, "a").unwrap(), first_has_save);
            fs::write(&source, [2]).unwrap();
            assert!(preserve(save, &journal, "b").unwrap());
            fs::write(&source, [3]).unwrap();
            for account in ["a", "b"] {
                assert!(!preserve(save, &journal, account).unwrap());
            }
            let first = save.join(format!("{BACKUP}-a"));
            assert_eq!(first.exists(), first_has_save);
            if first_has_save {
                assert_eq!(fs::read(first).unwrap(), [1]);
            }
            assert_eq!(fs::read(save.join(format!("{BACKUP}-b"))).unwrap(), [2]);
            assert!(!journal.join("core-change-checked").exists());
            assert!(!save.join(BACKUP).exists());
        }
    }

    #[test]
    fn fresh_game_never_warns_after_first_save() {
        let root = tempfile::tempdir().unwrap();
        let save = root.path();
        let journal = save.join("journal");
        assert!(!preserve(save, &journal, "local").unwrap());
        fs::write(save.join(ipc_protocol::SRAM_FILE_NAME), [1]).unwrap();
        assert!(!preserve(save, &journal, "local").unwrap());
        assert!(!save.join(BACKUP).exists());
    }
}
