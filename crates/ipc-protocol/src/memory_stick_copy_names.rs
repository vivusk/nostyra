//! Names of the copies of memory stick saves that are made before another core plays: the path
//! of a file with `%2F` for `/`, and `%25` for `%` where that would otherwise read as one of
//! the two: `PSP%2FSAVEDATA%2F<dir>%2F<file>.before-import-<core id>[-<account>]`.

use crate::memory_stick_saves::stick_save_key;

/// Name of the copy of the file `path`. `suffix`: `copy_suffix` of the core.
pub fn stick_copy_name(path: &str, suffix: &str) -> String {
    format!("{}{suffix}", copy_name(path))
}

/// The save ([`stick_save_key`]) that the copy `name` with this `suffix` is a part of; `None`
/// for every other file.
pub fn save_of_stick_copy(name: &str, suffix: &str) -> Option<String> {
    let path = name.strip_suffix(suffix)?;
    stick_save_key(&stick_path(path))
}

fn copy_name(path: &str) -> String {
    path.replace("%25", "%2525")
        .replace("%2F", "%252F")
        .replace('/', "%2F")
}

fn stick_path(copy_name: &str) -> String {
    copy_name.replace("%2F", "/").replace("%25", "%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_copy_tells_the_save() {
        let suffix = ".before-import-core";
        for path in [
            "PSP/SAVEDATA/Game1/DATA.BIN",
            "PSP/SAVEDATA/GAME1/100%25 %2F.BIN",
        ] {
            let copy = stick_copy_name(path, suffix);
            assert!(!copy.contains('/') && copy.ends_with(suffix), "{copy}");
            let save = save_of_stick_copy(&copy, suffix);
            assert_eq!(save.as_deref(), Some("PSP/SAVEDATA/GAME1"));
            assert_eq!(save_of_stick_copy(&copy, ".before-import-other"), None);
        }
        assert_eq!(
            save_of_stick_copy("save.srm.before-import-core", suffix),
            None
        );
    }

    #[test]
    fn the_path_can_be_read_back_from_the_name() {
        assert_eq!(
            copy_name("PSP/SAVEDATA/X/%83Z 5%25.DAT"),
            "PSP%2FSAVEDATA%2FX%2F%83Z 5%2525.DAT"
        );
        let mut paths = vec![String::new()];
        for _ in 0..6 {
            let longer = paths
                .iter()
                .flat_map(|path| ["", "/", "%", "2", "5", "F"].map(|part| format!("{path}{part}")));
            paths = longer.collect();
            for path in &paths {
                let name = copy_name(path);
                assert!(!name.contains('/'));
                assert_eq!(&stick_path(&name), path);
            }
        }
    }
}
