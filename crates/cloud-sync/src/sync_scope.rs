//! Which files of a unit take part in sync: one predicate, applied to the local
//! snapshot, the base and the remote manifest alike (`sync_scope_maps`), so a path
//! out of scope is never pushed, pulled or tombstoned on either side — a states
//! toggle switched off on one PC never deletes states on another.

use std::collections::BTreeSet;

use ipc_protocol::{
    is_browser_swap_file, StateSlotId, CONTENT_EEPROM_FILE_NAME, MAX_STATE_SLOT,
    OWN_CLOCK_FILE_NAME, OWN_CORE_STATE_PREFIX, RTC_FILE_NAME, SRAM_FILE_NAME,
    STATE_SLOT_FILE_EXTS, WEB_STATE_PREFIX,
};
use serde::{Deserialize, Serialize};

use crate::sync_unit::is_plain_name;

/// Files larger than this are never uploaded or downloaded (skipped + logged).
pub const MAX_SYNC_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Size cap of a [`SyncScope::only_small_json`] unit (what the reader of a core choice accepts).
const MAX_SMALL_JSON_BYTES: u64 = 4 * 1024;

/// Dolphin's shader / texture cache inside the save folder: rebuilt on demand.
const EXCLUDED_DIR: [&str; 2] = ["User", "Cache"];

/// The user's sync settings that shape the scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncScope {
    /// "Also sync save states": `slotN.*` / `auto.*` (desktop, `web-` and
    /// `nostyra-` stems).
    pub sync_states: bool,
    /// Android restricts sync to in-game saves and compatible numbered slots.
    pub android: bool,
    /// Read only with `android`: the numbered slots of our own cores
    /// (`nostyra-slotN.*`), which play the same everywhere, whatever `sync_states` says
    /// about the slots of the system's default core.
    pub own_core_states: bool,
    /// Only `<plain name>.json` files of at most 4 KiB at the folder root (the core choices);
    /// the other flags then do not matter.
    pub only_small_json: bool,
    /// Per-file size cap ([`MAX_SYNC_FILE_BYTES`]; smaller in tests).
    pub max_file_bytes: u64,
}

impl Default for SyncScope {
    fn default() -> Self {
        Self {
            sync_states: true,
            android: false,
            own_core_states: false,
            only_small_json: false,
            max_file_bytes: MAX_SYNC_FILE_BYTES,
        }
    }
}

impl SyncScope {
    /// The one scope rule: `path` (relative, `/`-separated) of `size` bytes syncs.
    pub fn in_scope(&self, path: &str, size: u64) -> bool {
        !self.excluded_path(path) && !self.over_cap(size)
    }

    /// Whether a file of `size` bytes is over the per-file cap.
    pub fn over_cap(&self, size: u64) -> bool {
        let cap = if self.only_small_json {
            self.max_file_bytes.min(MAX_SMALL_JSON_BYTES)
        } else {
            self.max_file_bytes
        };
        size > cap
    }

    /// Path-only part of the scope (exclusions + states toggle).
    pub fn excluded_path(&self, path: &str) -> bool {
        if self.only_small_json {
            return !path.strip_suffix(".json").is_some_and(is_plain_name);
        }
        if is_state_thumbnail(path) {
            return true;
        }
        if self.android {
            let included = match LateName::of(path) {
                Some(group) => self.includes(group),
                None => matches!(
                    path,
                    SRAM_FILE_NAME | RTC_FILE_NAME | CONTENT_EEPROM_FILE_NAME | "pcsx-card2.mcd"
                ),
            };
            return !included;
        }
        if is_excluded_dir(path) {
            return true;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tmp")
            || is_browser_swap_file(name)
            || lower.contains(".before-import-")
            || lower.contains(".conflict-")
        {
            return true;
        }
        !self.sync_states && !path.contains('/') && is_state_slot_file(name)
    }

    /// Whether the Android scope covers the files of `group`.
    fn includes(&self, group: LateName) -> bool {
        match group {
            LateName::Slots => self.sync_states,
            LateName::OwnCoreSlots => self.own_core_states,
            LateName::OwnCoreClock => true,
        }
    }

    /// The late groups this scope covers (none on desktop, whose base does not use them).
    pub(crate) fn late_names(&self) -> BTreeSet<LateName> {
        LateName::ALL
            .into_iter()
            .filter(|group| self.android && self.includes(*group))
            .collect()
    }
}

/// Files that joined the Android scope after its first version, or join it by a setting.
/// A phone's base lists every file of the cloud, so for these it must also record whether
/// they were in scope: only then does a missing local file mean "deleted here"
/// (`BaseManifest::knows`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LateName {
    /// `slotN.*`
    Slots,
    /// `nostyra-slotN.*`
    OwnCoreSlots,
    /// `rtc.nostyra.bin`
    OwnCoreClock,
}

impl LateName {
    const ALL: [Self; 3] = [Self::Slots, Self::OwnCoreSlots, Self::OwnCoreClock];

    /// The group of `path`, if it is in one.
    pub(crate) fn of(path: &str) -> Option<Self> {
        if path == OWN_CLOCK_FILE_NAME {
            Some(Self::OwnCoreClock)
        } else if is_numbered_slot(path) {
            Some(Self::Slots)
        } else {
            let own = path.strip_prefix(OWN_CORE_STATE_PREFIX)?;
            is_numbered_slot(own).then_some(Self::OwnCoreSlots)
        }
    }
}

/// `User/Cache` itself or anything below it (case-insensitive, as on Windows).
pub fn is_excluded_dir(path: &str) -> bool {
    let mut parts = path.split('/');
    EXCLUDED_DIR.iter().all(|want| {
        parts
            .next()
            .is_some_and(|part| part.eq_ignore_ascii_case(want))
    })
}

pub(crate) fn is_state_thumbnail(path: &str) -> bool {
    !path.contains('/') && path.ends_with(".png") && is_state_slot_file(path)
}

fn is_numbered_slot(path: &str) -> bool {
    path.starts_with("slot") && is_state_slot_file(path)
}

/// A save-state slot file at the folder root: `<stem>.<state|json|png>` where the
/// stem is a [`StateSlotId`] stem, optionally with the prefix of the web edition or of
/// our own cores.
fn is_state_slot_file(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !STATE_SLOT_FILE_EXTS.contains(&ext) {
        return false;
    }
    let stem = [WEB_STATE_PREFIX, OWN_CORE_STATE_PREFIX]
        .iter()
        .find_map(|prefix| stem.strip_prefix(prefix))
        .unwrap_or(stem);
    (0..=MAX_STATE_SLOT)
        .map(StateSlotId::Numbered)
        .chain([StateSlotId::Auto])
        .any(|id| id.file_stem() == stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusions_and_states_table() {
        let on = SyncScope::default();
        let off = SyncScope {
            sync_states: false,
            ..on
        };
        // (path, in scope with states on, with states off)
        let table = [
            ("save.srm", true, true),
            ("save.web.srm", true, true),
            ("rtc.bin", true, true),
            ("content.eeprom", true, true),
            ("PSP/SAVEDATA/ULUS10041/DATA.BIN", true, true),
            ("User/GC/USA/Card A/x.gci", true, true),
            ("User/Cache/Shaders/a.cache", false, false),
            ("user/cache/x", false, false),
            ("User/Cachet/x", true, true),
            ("save.srm.tmp", false, false),
            ("save.srm.crswap", false, false),
            ("save.srm.before-import-261109-101010", false, false),
            ("save.srm.conflict-261109", false, false),
            ("slot1.state", true, false),
            ("slot9.png", false, false),
            ("auto.png", false, false),
            ("web-slot0.png", false, false),
            ("artwork.png", true, true),
            ("auto.json", true, false),
            ("web-slot1.state", true, false),
            ("web-auto.state", true, false),
            ("nostyra-slot0.state", true, false),
            ("nostyra-slot9.json", true, false),
            ("nostyra-auto.state", true, false),
            ("nostyra-auto.json", true, false),
            ("nostyra-slot3.png", false, false),
            ("nostyra-auto.png", false, false),
            ("nostyra-slot10.state", true, true),
            ("nostyra-web-slot1.state", true, true),
            ("nostyra-notes.json", true, true),
            ("slot10.state", true, true),
            ("slot1.srm", true, true),
            ("User/auto.json", true, true),
        ];
        for (path, with_states, without) in table {
            assert_eq!(on.in_scope(path, 1), with_states, "{path} states on");
            assert_eq!(off.in_scope(path, 1), without, "{path} states off");
        }
    }

    #[test]
    fn size_cap() {
        let scope = SyncScope::default();
        assert!(scope.in_scope("save.srm", MAX_SYNC_FILE_BYTES));
        assert!(!scope.in_scope("save.srm", MAX_SYNC_FILE_BYTES + 1));
        assert!(is_excluded_dir("User/Cache") && !is_excluded_dir("User"));
    }

    #[test]
    fn only_small_json_takes_small_plain_json_files_at_the_root() {
        let scope = SyncScope {
            only_small_json: true,
            sync_states: false,
            ..SyncScope::default()
        };
        // `auto.json` / `slot1.json` are no save states here.
        for path in ["snes.json", "system_2-x.json", "auto.json", "slot1.json"] {
            assert!(scope.in_scope(path, MAX_SMALL_JSON_BYTES), "{path}");
            assert!(!scope.in_scope(path, MAX_SMALL_JSON_BYTES + 1), "{path}");
        }
        for path in [
            "nested/snes.json",
            ".json",
            "._snes.json",
            "snes (1).json",
            "snes.json.tmp",
            "snes.conflict-1.json",
            "snes.txt",
            "save.srm",
        ] {
            assert!(!scope.in_scope(path, 1), "{path}");
        }
        assert!(scope.late_names().is_empty());
    }

    #[test]
    fn android_scope_includes_in_game_saves_and_excludes_states() {
        let scope = SyncScope {
            android: true,
            sync_states: false,
            ..SyncScope::default()
        };
        for path in ["save.srm", "rtc.bin", "content.eeprom", "pcsx-card2.mcd"] {
            assert!(scope.in_scope(path, 10), "{path}");
        }
        for path in [
            "slot1.state",
            "nostyra-slot1.state",
            "nostyra-auto.state",
            "save.web.srm",
            "nested/save.srm",
            "android-accounts/local/content.eeprom",
        ] {
            assert!(!scope.in_scope(path, 10), "{path}");
        }
    }

    #[test]
    fn android_flags_cover_their_own_slots_only() {
        // (path, with sync_states only, with own_core_states only)
        let table = [
            ("save.srm", true, true),
            ("rtc.nostyra.bin", true, true),
            ("slot1.state", true, false),
            ("slot1.json", true, false),
            ("nostyra-slot1.state", false, true),
            ("nostyra-slot9.json", false, true),
            ("nostyra-slot1.png", false, false),
            ("slot1.png", false, false),
            ("nostyra-slot10.state", false, false),
            ("nostyra-auto.state", false, false),
            ("nostyra-web-slot1.state", false, false),
            ("nostyra-nostyra-slot1.state", false, false),
            ("nested/nostyra-slot1.state", false, false),
            ("content.eeprom256", false, false),
            ("rtc.nostyra.bin.before-import-snes9x", false, false),
        ];
        let scope = |sync_states, own_core_states| SyncScope {
            android: true,
            sync_states,
            own_core_states,
            ..SyncScope::default()
        };
        for (path, slots, own) in table {
            assert_eq!(scope(true, false).in_scope(path, 1), slots, "{path}");
            assert_eq!(scope(false, true).in_scope(path, 1), own, "{path}");
        }
        use LateName::{OwnCoreClock, OwnCoreSlots, Slots};
        assert_eq!(
            scope(true, false).late_names(),
            [Slots, OwnCoreClock].into()
        );
        assert_eq!(
            scope(false, true).late_names(),
            [OwnCoreSlots, OwnCoreClock].into()
        );
        assert!(SyncScope::default().late_names().is_empty(), "desktop");
        for path in ["save.srm", "rtc.bin", "content.eeprom", "slot10.state"] {
            assert_eq!(LateName::of(path), None, "{path}");
        }
    }
}
