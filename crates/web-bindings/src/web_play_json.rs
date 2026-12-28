//! What the web player shares with the desktop besides names: the rule that refuses
//! a web save state made by another EmulatorJS core or build (same wording as the
//! desktop's strict-version refusal), and the pending play-session record the
//! desktop imports from `sessions/pending/` (Q5: matched by content sha1).

use ipc_protocol::{
    copy_suffix, is_browser_swap_file, state_incompatibility, PendingSessionRecord, StateSidecar,
    INTERRUPTED_STICK_WRITES, OWN_WII_SAVES_FILE_NAME, RTC_FILE_NAME, SRAM_FILE_NAME,
    UNFINISHED_STICK_FILE_ENDING, WEB_SRAM_FILE_NAME,
};
use serde::Serialize;

use crate::naming_json::WEB_CORE_VERSION;

/// Display name in refusal reasons ("Made by another EmulatorJS version").
const WEB_CORE_LABEL: &str = "EmulatorJS";

/// Why the web player refuses a state with this sidecar JSON for `ejs_core`, or
/// `None` when it may load. An unreadable sidecar is not refused (the desktop lists
/// such slots as loadable too); another core or EmulatorJS build is.
pub fn web_state_refusal(sidecar_json: &str, ejs_core: &str) -> Option<String> {
    let sidecar: StateSidecar = serde_json::from_str(sidecar_json).ok()?;
    if !sidecar.core_name.is_empty() && sidecar.core_name != ejs_core {
        return Some(format!("Made by another core ({})", sidecar.core_name));
    }
    let why = state_incompatibility(&sidecar, true, Some(WEB_CORE_VERSION), None)?;
    Some(capitalized(&why.reason(WEB_CORE_LABEL)))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Names of the per-game files the web player shares with the desktop.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataFileNames {
    pub sram: &'static str,
    pub web_sram: &'static str,
    pub rtc: &'static str,
    /// There while a save on a memory stick is half written, by our core on the desktop and
    /// by the web.
    pub stick_core_write: &'static str,
    pub stick_web_write: &'static str,
}

pub const DATA_FILE_NAMES: DataFileNames = DataFileNames {
    sram: SRAM_FILE_NAME,
    web_sram: WEB_SRAM_FILE_NAME,
    rtc: RTC_FILE_NAME,
    stick_core_write: INTERRUPTED_STICK_WRITES[0],
    stick_web_write: INTERRUPTED_STICK_WRITES[1],
};

/// The save on a memory stick that the file `path` in a save folder belongs to, the same text
/// for all its files; `None` for a file that is no part of a save. What an interrupted write
/// of the browser has left beside a file is none. The file with all saves of a Wii game takes
/// the same way into the folder, as a save of one file.
pub fn stick_save_key(path: &str) -> Option<String> {
    let whole = (path == OWN_WII_SAVES_FILE_NAME).then(|| path.to_owned());
    whole.or_else(|| ipc_protocol::stick_save_key(path).filter(|_| !is_browser_swap_file(path)))
}

/// Name of the copy of the stick's file `path` that is made before the core `core_id` plays;
/// `None` for a file that is no part of a save, or only a draft of one.
pub fn stick_copy_name(path: &str, core_id: &str) -> Option<String> {
    let draft = path
        .to_ascii_lowercase()
        .ends_with(UNFINISHED_STICK_FILE_ENDING);
    stick_save_key(path).filter(|_| !draft)?;
    Some(ipc_protocol::stick_copy_name(
        path,
        &copy_suffix(core_id, None),
    ))
}

/// The save (as in [`stick_save_key`]) that such a copy is a part of.
pub fn save_of_stick_copy(name: &str, core_id: &str) -> Option<String> {
    ipc_protocol::save_of_stick_copy(name, &copy_suffix(core_id, None))
}

/// `sessions/pending/<started_ms>-web.json`'s name (runner files use the pid).
pub fn web_pending_session_file_name(started_unix_ms: u64) -> String {
    format!("{started_unix_ms}-web.json")
}

/// JSON of a web play session for the desktop's pending import (`exit_code` 0:
/// the web records only sessions that ended normally or by closing the player).
pub fn web_pending_session_json(
    rom_path: &str,
    started_at: i64,
    play_seconds: u64,
    content_sha1: &str,
) -> String {
    let record = PendingSessionRecord {
        rom_path: rom_path.to_string(),
        started_at,
        play_seconds,
        exit_code: 0,
        content_sha1: Some(content_sha1.to_string()),
    };
    serde_json::to_string(&record).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::naming_json::web_state_sidecar;

    #[test]
    fn web_states_of_this_core_and_build_load_others_are_refused() {
        let ours = web_state_sidecar("snes9x", 1, None, None, b"x");
        assert_eq!(web_state_refusal(&ours, "snes9x"), None);
        assert_eq!(
            web_state_refusal(&ours, "mgba").as_deref(),
            Some("Made by another core (snes9x)")
        );
        let older = ours.replace(WEB_CORE_VERSION, "emulatorjs-4.2.2");
        assert_eq!(
            web_state_refusal(&older, "snes9x").as_deref(),
            Some("Made by another EmulatorJS version")
        );
        assert_eq!(web_state_refusal("not json", "snes9x"), None);
    }

    #[test]
    fn a_memory_stick_has_the_desktop_rule_and_names() {
        let wii = "wii-saves.bin";
        assert_eq!(stick_save_key(wii).as_deref(), Some(wii));
        let key = stick_save_key("PSP/SaveData/Ulus1/DATA.BIN");
        assert_eq!(key.as_deref(), Some("PSP/SAVEDATA/ULUS1"));
        for path in ["PSP/SAVEDATA/ULUS1/DATA.BIN.crswap", "PSP/GAME/ULUS1/A"] {
            assert_eq!(stick_save_key(path), None, "{path}");
        }
        let copy = stick_copy_name("PSP/SAVEDATA/Ulus1/DATA.BIN", "core").unwrap();
        assert_eq!(copy, "PSP%2FSAVEDATA%2FUlus1%2FDATA.BIN.before-import-core");
        assert_eq!(save_of_stick_copy(&copy, "core"), key);
        assert_eq!(save_of_stick_copy(&copy, "other"), None);
        for path in ["PSP/SAVEDATA/ULUS1/DATA.BIN.Nostyra.tmp", "save.srm"] {
            assert_eq!(stick_copy_name(path, "core"), None, "{path}");
        }
        let names = serde_json::to_value(&DATA_FILE_NAMES).unwrap();
        assert_eq!(names["stickCoreWrite"], "complete.nostyra.tmp");
        assert_eq!(names["stickWebWrite"], "memory-stick.web.tmp");
    }

    #[test]
    fn pending_session_is_a_desktop_record_with_the_content_sha1() {
        let json = web_pending_session_json("web:ab12cd34/Game.sfc", 1_700_000_000, 75, "6B47");
        let record: PendingSessionRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(record.rom_path, "web:ab12cd34/Game.sfc");
        assert_eq!(
            (record.started_at, record.play_seconds, record.exit_code),
            (1_700_000_000, 75, 0)
        );
        assert_eq!(record.content_sha1.as_deref(), Some("6B47"));
        assert_eq!(
            web_pending_session_file_name(1_700_000_000_123),
            "1700000000123-web.json"
        );
    }
}
