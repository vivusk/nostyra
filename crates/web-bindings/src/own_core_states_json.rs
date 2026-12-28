//! Save states of our own cores in the browser. They are the desktop's files: the same
//! core runs on both sides and its states are the same everywhere, so names, sidecars and
//! rules are the desktop's too.

use std::collections::BTreeMap;
use std::path::Path;

use ipc_protocol::{
    pack_state, plan_core_switch_backup, state_file_for, unpack_state, StateSidecar, StateSlotId,
    MAX_STATE_SLOT, OWN_CORE_STATE_PREFIX,
};

use crate::naming_json::crc32;

/// `nostyra-slot<n>` (`slot` 0..=9) or `nostyra-auto` (`slot` < 0); `None` past the last
/// slot.
pub fn own_state_stem(slot: i32) -> Option<String> {
    let id = match u8::try_from(slot) {
        Ok(slot) => StateSlotId::Numbered(Some(slot).filter(|slot| *slot <= MAX_STATE_SLOT)?),
        Err(_) if slot < 0 => StateSlotId::Auto,
        Err(_) => return None,
    };
    let file = state_file_for(Path::new(""), OWN_CORE_STATE_PREFIX, id, "state");
    Some(file.file_stem()?.to_str()?.to_owned())
}

/// What a new state's sidecar records besides the state itself.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnStateFacts {
    pub core_name: String,
    pub core_version: String,
    pub created_at: u64,
    pub sram_crc32: Option<u32>,
    pub save_file_crc32: Option<u32>,
    /// Memory cards named after the game, by file name.
    #[serde(default)]
    pub card_files_crc32: BTreeMap<String, u32>,
    pub rom_patch_crc32: Option<u32>,
}

pub fn own_state_sidecar(facts: OwnStateFacts, state: &[u8]) -> String {
    let sidecar = StateSidecar {
        core_name: facts.core_name,
        core_version: facts.core_version,
        created_at: facts.created_at,
        sram_crc32: facts.sram_crc32,
        save_file_crc32: facts.save_file_crc32,
        card_files_crc32: facts.card_files_crc32,
        rom_patch_crc32: facts.rom_patch_crc32,
        state_len: Some(state.len() as u64),
        state_crc32: Some(crc32(state)),
        ..StateSidecar::default()
    };
    serde_json::to_string_pretty(&sidecar).unwrap_or_default()
}

/// What the `.state` file of `state` holds.
pub fn own_state_file(state: &[u8]) -> Vec<u8> {
    pack_state(state).into_owned()
}

/// The state in a `.state` file of the core `core_id`; `None` = damaged or too large.
pub fn own_state_of_file(file: Vec<u8>, core_id: &str) -> Option<Vec<u8>> {
    unpack_state(file, system_catalog::core(core_id)?.max_state_bytes).ok()
}

/// Why the core `core_name` cannot load a state with this sidecar. The core itself refuses
/// states of a newer version.
pub fn own_state_refusal(sidecar_json: &str, core_name: &str) -> Option<String> {
    let sidecar: StateSidecar = serde_json::from_str(sidecar_json).ok()?;
    let other = !sidecar.core_name.is_empty() && sidecar.core_name != core_name;
    other.then(|| format!("Made by another core ({})", sidecar.core_name))
}

/// JSON of the copies to make before `core_id` starts; `null` = none.
pub fn core_switch_plan_json(
    names: &[String],
    core_id: &str,
    standard_core_id: &str,
    other_core_ids: &[String],
) -> String {
    let others: Vec<&str> = other_core_ids.iter().map(String::as_str).collect();
    let plan = plan_core_switch_backup(names, core_id, standard_core_id, &others, None);
    serde_json::to_string(&plan).unwrap_or_else(|_| "null".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_have_the_desktop_names() {
        assert_eq!(own_state_stem(3).as_deref(), Some("nostyra-slot3"));
        assert_eq!(own_state_stem(-1).as_deref(), Some("nostyra-auto"));
        assert_eq!(own_state_stem(10), None);
        assert_eq!(own_state_stem(1000), None);
    }

    #[test]
    fn a_state_file_is_one_of_the_desktop() {
        let state = vec![7; 5000];
        let file = own_state_file(&state);
        assert!(file.len() < 100);
        let read = |file: &[u8], core| own_state_of_file(file.to_vec(), core);
        assert_eq!(read(&file, "nostyra_nes"), Some(state.clone()));
        assert_eq!(read(&state, "nostyra_nes"), Some(state), "of 0.7");
        assert_eq!(read(&file[..20], "nostyra_nes"), None);
        assert_eq!(read(&file, "no_core"), None);
    }

    #[test]
    fn a_sidecar_is_one_of_the_desktop() {
        let facts = r#"{"coreName":"nostyra_psx","coreVersion":"0.8.0","createdAt":5,"sramCrc32":7,"saveFileCrc32":8,"romPatchCrc32":null}"#;
        let json = own_state_sidecar(serde_json::from_str(facts).unwrap(), b"abc");
        let sidecar: StateSidecar = serde_json::from_str(&json).unwrap();
        assert_eq!(sidecar.core_name, "nostyra_psx");
        assert_eq!(
            (sidecar.sram_crc32, sidecar.save_file_crc32),
            (Some(7), Some(8))
        );
        assert_eq!((sidecar.rom_patch_crc32, sidecar.build), (None, None));
        assert!(sidecar.card_files_crc32.is_empty());
        let facts = r#"{"coreName":"nostyra_dreamcast","coreVersion":"0.8.0","createdAt":5,"sramCrc32":null,"saveFileCrc32":null,"cardFilesCrc32":{"T.B1.bin":9},"romPatchCrc32":null}"#;
        let with_cards = own_state_sidecar(serde_json::from_str(facts).unwrap(), b"abc");
        assert!(with_cards
            .replace([' ', '\n'], "")
            .contains(r#""card_files_crc32":{"T.B1.bin":9}"#));
        assert_eq!(own_state_refusal(&json, "nostyra_psx"), None);
        assert_eq!(
            own_state_refusal(&json, "nostyra_nes").as_deref(),
            Some("Made by another core (nostyra_psx)")
        );
        assert_eq!(own_state_refusal("damaged", "nostyra_nes"), None);
    }

    #[test]
    fn a_first_start_copies_the_save_and_the_way_back_too() {
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let others = names(&["nostyra_snes"]);
        let plan = |list: &[&str], core: &str| {
            let json = core_switch_plan_json(&names(list), core, "snes9x", &others);
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        assert!(plan(&["save.srm"], "snes9x").is_null());
        let first = plan(&["save.srm", "web-auto.state"], "nostyra_snes");
        let copy = "save.srm.before-import-nostyra_snes";
        assert_eq!(first["copies"], serde_json::json!([["save.srm", copy]]));
        assert_eq!(first["firstStart"], true);
        assert_eq!(first["marker"], "no-save.before-import-nostyra_snes");
        let again = plan(&["save.srm", copy], "nostyra_snes");
        assert_eq!(again["copies"], serde_json::json!([]));
        assert_eq!(again["firstStart"], false);
        let back = plan(&["save.srm", copy], "snes9x");
        assert_eq!(back["copies"][0][1], "save.srm.before-import-snes9x");
    }
}
