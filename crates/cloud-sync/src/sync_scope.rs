//! Which files of a unit take part in sync: one predicate, applied to the local
//! snapshot, the base and the remote manifest alike (`sync_scope_maps`), so a path
//! out of scope is never pushed, pulled or tombstoned on either side — a states
//! toggle switched off on one PC never deletes states on another.

use std::collections::BTreeSet;

use ipc_protocol::{
    is_browser_swap_file, is_card_file_name, memory_stick_save, StateSlotId,
    CONTENT_EEPROM_FILE_NAME, MAX_STATE_SLOT, OWN_CLOCK_FILE_NAME, OWN_CORE_STATE_PREFIX,
    OWN_GAMECUBE_CARD_FILE_NAME, OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME, RTC_FILE_NAME,
    SECOND_CARD_FILE_NAME, SRAM_FILE_NAME, STATE_SLOT_FILE_EXTS, WEB_SRAM_FILE_NAME,
    WEB_STATE_PREFIX,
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
    /// A phone: restricts sync to in-game saves and the states other devices can load. Of a PSP
    /// memory stick that is what `ipc_protocol::memory_stick_save` calls a save: the rest
    /// stays in the cloud, and would need a [`LateName`] to join later.
    pub android: bool,
    /// Read only with `android`: the states of our own cores (`nostyra-slotN.*`,
    /// `nostyra-auto.*`), which play the same everywhere, whatever `sync_states` says
    /// about those of the system's standard core.
    pub own_core_states: bool,
    /// Read only with `android`: a browser, which has a player of its own besides our cores
    /// and keeps the saves and states of that under names of their own (`save.web.srm`,
    /// `web-slotN.*`, `web-auto.*`).
    pub web_files: bool,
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
            web_files: false,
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
            let included = match self.late_name(path) {
                Some(group) => self.includes(group),
                None => {
                    matches!(
                        path,
                        SRAM_FILE_NAME
                            | RTC_FILE_NAME
                            | CONTENT_EEPROM_FILE_NAME
                            | SECOND_CARD_FILE_NAME
                            | OWN_GAMECUBE_CARD_FILE_NAME
                            | OWN_WII_SAVES_FILE_NAME
                            | OWN_PS2_CARD_FILE_NAME
                    ) || (memory_stick_save(path).is_some() && !stays_on_device(path))
                }
            };
            return !included;
        }
        if is_excluded_dir(path) || stays_on_device(path) {
            return true;
        }
        self.late_name(path)
            .is_some_and(|group| !self.includes(group))
    }

    /// The late group of `path`. A phone and a desktop group the files differently.
    pub(crate) fn late_name(&self, path: &str) -> Option<LateName> {
        if self.only_small_json {
            None
        } else if self.android {
            LateName::on_phone(path)
        } else {
            (!path.contains('/') && is_state_slot_file(path)).then_some(LateName::States)
        }
    }

    /// Whether this scope covers the files of `group`.
    fn includes(&self, group: LateName) -> bool {
        match group {
            LateName::States => !self.android && self.sync_states,
            LateName::Slots | LateName::Resume => self.android && self.sync_states,
            LateName::OwnCoreSlots | LateName::OwnCoreResume => {
                self.android && self.own_core_states
            }
            LateName::WebFiles => self.android && self.web_files,
            LateName::OwnCoreClock | LateName::CardFiles => self.android,
        }
    }

    /// The late groups this scope covers.
    pub(crate) fn late_names(&self) -> BTreeSet<LateName> {
        LateName::ALL
            .into_iter()
            .filter(|group| !self.only_small_json && self.includes(*group))
            .collect()
    }
}

/// Files that a setting or an app update can bring into the scope of a device. The base
/// lists every file of the cloud, so for these it must also record whether they were in
/// scope: only then does a missing local file mean "deleted here" (`BaseManifest::knows`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LateName {
    /// Desktop: every save state ([`SyncScope::sync_states`]).
    States,
    /// Phone: `slotN.*`
    Slots,
    /// Phone: `nostyra-slotN.*`
    OwnCoreSlots,
    /// Phone: `auto.*`
    Resume,
    /// Phone: `nostyra-auto.*`
    OwnCoreResume,
    /// Phone: `rtc.nostyra.bin`
    OwnCoreClock,
    /// Phone: memory cards named after the game (`ipc_protocol::CARD_FILE_ENDINGS`)
    CardFiles,
    /// Phone: files of the web edition's other player ([`SyncScope::web_files`])
    WebFiles,
}

impl LateName {
    const ALL: [Self; 8] = [
        Self::States,
        Self::Slots,
        Self::OwnCoreSlots,
        Self::Resume,
        Self::OwnCoreResume,
        Self::OwnCoreClock,
        Self::CardFiles,
        Self::WebFiles,
    ];

    fn on_phone(path: &str) -> Option<Self> {
        if path == OWN_CLOCK_FILE_NAME {
            Some(Self::OwnCoreClock)
        } else if is_card_file_name(path) {
            Some(Self::CardFiles)
        } else if path == WEB_SRAM_FILE_NAME {
            Some(Self::WebFiles)
        } else if let Some(web) = path.strip_prefix(WEB_STATE_PREFIX) {
            Self::of_state(web, Self::WebFiles, Self::WebFiles)
        } else if let Some(own) = path.strip_prefix(OWN_CORE_STATE_PREFIX) {
            Self::of_state(own, Self::OwnCoreSlots, Self::OwnCoreResume)
        } else {
            Self::of_state(path, Self::Slots, Self::Resume)
        }
    }

    /// `path`: without the prefix of our own cores.
    fn of_state(path: &str, slots: Self, resume: Self) -> Option<Self> {
        let (stem, ext) = path.rsplit_once('.')?;
        if !STATE_SLOT_FILE_EXTS.contains(&ext) {
            None
        } else if stem == StateSlotId::Auto.file_stem() {
            Some(resume)
        } else {
            is_numbered_slot(path).then_some(slots)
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

/// Unfinished files and copies that were set aside, in every folder.
fn stays_on_device(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".tmp")
        || is_browser_swap_file(name)
        || lower.contains(".before-import-")
        || lower.contains(".conflict-")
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
pub(crate) fn is_state_slot_file(name: &str) -> bool {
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
    fn desktop_scope_has_the_cards_of_all_four_dreamcast_controllers() {
        let scope = SyncScope {
            sync_states: false,
            ..SyncScope::default()
        };
        for end in ipc_protocol::CARD_FILE_ENDINGS {
            let card = format!("NSTY-00001{end}");
            assert!(scope.in_scope(&card, 128 * 1024), "{card}");
            let copy = format!("{card}.before-import-flycast");
            assert!(!scope.in_scope(&copy, 128 * 1024), "{copy}");
        }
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
            ("gamecube-card-a.raw", true, true),
            ("wii-saves.bin", true, true),
            ("wii-saves.bin.tmp", false, false),
            ("ps2-card-1.ps2", true, true),
            ("User/GC/USA/Card A/x.gci", false, false),
            ("User/Cache/nostyra-gamecube.pipelines", false, false),
            ("slot1.state", true, false),
            ("slot1.json", true, false),
            ("auto.state", true, false),
            ("auto.json", true, false),
            ("auto.png", false, false),
            ("web-auto.state", false, false),
            ("nostyra-slot1.state", false, true),
            ("nostyra-slot9.json", false, true),
            ("nostyra-slot1.png", false, false),
            ("slot1.png", false, false),
            ("nostyra-slot10.state", false, false),
            ("nostyra-auto.state", false, true),
            ("nostyra-auto.json", false, true),
            ("nostyra-auto.png", false, false),
            ("nested/nostyra-auto.state", false, false),
            ("nostyra-web-slot1.state", false, false),
            ("nostyra-nostyra-slot1.state", false, false),
            ("nested/nostyra-slot1.state", false, false),
            ("content.eeprom256", false, false),
            ("T1401N.A1.bin", true, true),
            ("T1401N.D1.bin", true, true),
            ("nested/T1401N.A1.bin", false, false),
            ("T1401N.A1.bin.before-import-flycast", false, false),
            ("rtc.nostyra.bin.before-import-snes9x", false, false),
            ("PSP/SAVEDATA/ULUS10041/DATA.BIN", true, true),
            ("PSP/GAME/NOSTYRA/save/1.dat", true, true),
            ("PSP/GAME/ULUS10041/ADDON.EDAT", false, false),
            ("PSP/SYSTEM/ppsspp.ini", false, false),
            ("PSP/SAVEDATA/ULUS10041/DATA.BIN.nostyra.tmp", false, false),
            ("PSP/SAVEDATA/ULUS10041/slot1.state", true, true),
            (
                "PSP%2FSAVEDATA%2FULUS10041%2FDATA.BIN.before-import-nostyra_psp",
                false,
                false,
            ),
            ("complete.nostyra.tmp", false, false),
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
        use LateName::{CardFiles, OwnCoreClock, OwnCoreResume, OwnCoreSlots, Resume, Slots};
        assert_eq!(
            scope(true, false).late_names(),
            [Slots, Resume, OwnCoreClock, CardFiles].into()
        );
        assert_eq!(
            scope(false, true).late_names(),
            [OwnCoreSlots, OwnCoreResume, OwnCoreClock, CardFiles].into()
        );
        let phone = scope(true, true);
        for path in ["save.srm", "rtc.bin", "content.eeprom", "slot10.state"] {
            assert_eq!(phone.late_name(path), None, "{path}");
        }
        // Groups of their own: a phone whose app did not sync resume points yet has recorded
        // the slots, and must not take a missing resume point for a deleted one.
        assert_eq!(phone.late_name("auto.state"), Some(Resume));
        assert_eq!(phone.late_name("nostyra-auto.json"), Some(OwnCoreResume));
    }

    #[test]
    fn a_desktop_has_one_late_group_for_all_states() {
        let on = SyncScope::default();
        let off = SyncScope {
            sync_states: false,
            ..on
        };
        assert_eq!(on.late_names(), [LateName::States].into());
        assert!(off.late_names().is_empty());
        for path in [
            "slot1.state",
            "auto.json",
            "web-auto.state",
            "nostyra-slot1.state",
        ] {
            assert_eq!(on.late_name(path), Some(LateName::States), "{path}");
            assert_eq!(off.late_name(path), Some(LateName::States), "{path}");
        }
        for path in [
            "save.srm",
            "rtc.nostyra.bin",
            "User/auto.json",
            "slot10.state",
        ] {
            assert_eq!(on.late_name(path), None, "{path}");
        }
    }
}
