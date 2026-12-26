//! Which files of a PSP memory stick are one save. Both PSP cores use the game's save
//! folder as the stick, and one save there is several files (`PARAM.SFO` holds the
//! checksums of the others): only all of them together, from the same moment, are a save.
//! Whatever copies or syncs saves decides for a whole save, never file by file.

use crate::safe_relative_path::is_safe_relative_path;

/// The folder of all saves, one folder for each, and the folder of the program that our
/// core starts without a disc, where homebrew keeps its files.
const SAVES: &str = "PSP/SAVEDATA";
const OWN_PROGRAM: &str = "PSP/GAME/NOSTYRA";

/// In the save folder while the files of a save take their places: written by our PSP core
/// and by the web edition. After an interruption it stays there, and some files are new and
/// some old until the core or the page has finished it at the next start of the game.
pub const INTERRUPTED_STICK_WRITES: [&str; 2] = [CORE_STICK_WRITE, WEB_STICK_WRITE];
pub(crate) const CORE_STICK_WRITE: &str = "complete.nostyra.tmp";
pub(crate) const WEB_STICK_WRITE: &str = "memory-stick.web.tmp";

/// At the end of the names of files that our PSP core has not put in their places yet.
#[cfg(feature = "native")]
pub(crate) const UNFINISHED_STICK_FILE_ENDING: &str = ".nostyra.tmp";

/// The folder of the save that the file `path` (relative to the save folder, `/`-separated)
/// belongs to: `PSP/SAVEDATA/<dir>` or `PSP/GAME/NOSTYRA`. `None` for everything else on the
/// stick (add-ons, settings, caches) and for every path that could lead out of the folder.
///
/// The stick has no small and large letters: compare two results without regard to case
/// ([`stick_save_key`]). They are returned as written, for use as a path.
pub fn memory_stick_save(path: &str) -> Option<&str> {
    if !is_safe_relative_path(path) {
        return None;
    }
    // Both kinds of save are three folders deep.
    let (end, _) = path.match_indices('/').nth(2)?;
    let save = &path[..end];
    let (parent, _) = save.rsplit_once('/')?;
    (parent.eq_ignore_ascii_case(SAVES) || save.eq_ignore_ascii_case(OWN_PROGRAM)).then_some(save)
}

/// The same text for every way to write the save that `path` belongs to.
pub fn stick_save_key(path: &str) -> Option<String> {
    memory_stick_save(path).map(str::to_ascii_uppercase)
}

/// Whether there can be files of saves somewhere below the folder `path`.
#[cfg(feature = "native")]
pub(crate) fn may_hold_stick_saves(path: &str) -> bool {
    [SAVES, OWN_PROGRAM].iter().any(|root| {
        let mut both = path.split('/').zip(root.split('/'));
        both.all(|(part, root)| part.eq_ignore_ascii_case(root))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_is_one_folder_of_savedata_or_the_folder_of_our_program() {
        for (path, save) in [
            (
                "PSP/SAVEDATA/ULUS10041DATA00/DATA.BIN",
                "PSP/SAVEDATA/ULUS10041DATA00",
            ),
            ("PSP/SAVEDATA/X/deep/er/A", "PSP/SAVEDATA/X"),
            ("psp/SaveData/x/a", "psp/SaveData/x"),
            ("PSP/GAME/NOSTYRA/SAVE.DAT", "PSP/GAME/NOSTYRA"),
            ("PSP/GAME/nostyra/saves/1/A", "PSP/GAME/nostyra"),
        ] {
            assert_eq!(memory_stick_save(path), Some(save), "{path}");
        }
        for path in [
            "save.srm",
            "PSP/SAVEDATA",
            "PSP/SAVEDATA/X",
            "PSP/GAME/NOSTYRA",
            "PSP/GAME/ULUS10041/PARAM.SFO",
            "PSP/SYSTEM/ppsspp.ini",
            "PSP/SYSTEM/CACHE/X/A",
            "x/PSP/SAVEDATA/X/A",
            "PSP/SAVEDATA2/X/A",
        ] {
            assert_eq!(memory_stick_save(path), None, "{path}");
        }
    }

    #[test]
    fn no_save_lies_outside_the_folder() {
        for path in [
            "/PSP/SAVEDATA/X/A",
            "PSP/SAVEDATA/../A",
            "PSP/SAVEDATA/../../A",
            "PSP/SAVEDATA/X/../../../A",
            "PSP/SAVEDATA/./A",
            "PSP/SAVEDATA//A",
            "PSP/SAVEDATA/X/",
            "PSP/SAVEDATA/X/..\\..\\A",
            "PSP\\SAVEDATA\\X\\A",
            "PSP/SAVEDATA/X\\Y/A",
            "C:/PSP/SAVEDATA/X/A",
            "PSP/SAVEDATA/C:/A",
            "PSP/SAVEDATA/X./A",
            "PSP/SAVEDATA/X/NUL",
            "PSP/SAVEDATA/X/A\0",
        ] {
            assert_eq!(memory_stick_save(path), None, "{path:?}");
        }
    }

    #[test]
    fn letters_of_another_size_are_the_same_save() {
        let key = stick_save_key("PSP/SAVEDATA/Ulus1/A");
        assert_eq!(key.as_deref(), Some("PSP/SAVEDATA/ULUS1"));
        assert_eq!(stick_save_key("psp/savedata/uLUS1/b/c"), key);
        assert_ne!(stick_save_key("PSP/SAVEDATA/ULUS2/A"), key);
        assert_eq!(stick_save_key("save.srm"), None);
    }

    #[cfg(feature = "native")]
    #[test]
    fn only_folders_on_the_way_to_saves_are_worth_a_look() {
        for path in [
            "PSP",
            "psp/savedata",
            "PSP/SAVEDATA/X/deep",
            "PSP/GAME",
            "PSP/GAME/NOSTYRA/a",
        ] {
            assert!(may_hold_stick_saves(path), "{path}");
        }
        for path in ["User", "PSP/SYSTEM", "PSP/GAME/ULUS10041", "PSP/TEXTURES/X"] {
            assert!(!may_hold_stick_saves(path), "{path}");
        }
    }

    #[cfg(feature = "native")]
    /// The core cannot depend on this crate, and a name that changes only there would let
    /// half-written saves through.
    #[test]
    fn the_names_are_those_of_the_core() {
        let stick = include_str!("../../nostyra-psp/src/stick.rs");
        let names = include_str!("../../nostyra-psp/src/names.rs");
        assert!(stick.contains(&format!("COMPLETE: &str = {CORE_STICK_WRITE:?}")));
        assert!(names.contains(&format!(
            "UNFINISHED: &str = {UNFINISHED_STICK_FILE_ENDING:?}"
        )));
    }
}
