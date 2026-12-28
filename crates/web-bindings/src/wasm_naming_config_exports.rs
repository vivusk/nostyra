//! wasm32 only: naming (entries, web state stems, sidecars) and config-layer
//! exports. Same marshalling rules as `wasm_exports`.

use wasm_bindgen::prelude::*;

use crate::wasm_exports::{js_err, to_json};
use crate::{config_json, naming_json, own_core_states_json, web_play_json};

/// `<rom key> [ID]<ext>` for a new save folder / game layer.
#[wasm_bindgen]
pub fn new_entry_name(rom_name: &str, sha1: &str, ext: &str) -> Option<String> {
    naming_json::new_entry_name(rom_name, sha1, ext)
}

/// The existing entry of `sha1` among one folder's `names`.
#[wasm_bindgen]
pub fn find_entry_name(names: Vec<String>, sha1: &str, ext: &str) -> Option<String> {
    naming_json::find_entry_name(&names, sha1, ext)
}

/// `web-slot<n>` / `web-auto` (`slot` < 0).
#[wasm_bindgen]
pub fn web_state_stem(slot: i32) -> Option<String> {
    naming_json::state_stem(slot)
}

/// Sidecar JSON of a web save state.
#[wasm_bindgen]
pub fn web_state_sidecar(
    ejs_core: &str,
    created_at: f64,
    sram_crc32: Option<u32>,
    rom_patch_crc32: Option<u32>,
    state: &[u8],
) -> String {
    naming_json::web_state_sidecar(
        ejs_core,
        created_at as u64,
        sram_crc32,
        rom_patch_crc32,
        state,
    )
}

/// Why a web state (sidecar JSON) cannot load into `ejs_core`; `undefined` = it can.
#[wasm_bindgen]
pub fn web_state_refusal(sidecar_json: &str, ejs_core: &str) -> Option<String> {
    web_play_json::web_state_refusal(sidecar_json, ejs_core)
}

/// `nostyra-slot<n>` / `nostyra-auto` (`slot` < 0): the desktop's names for our own cores.
#[wasm_bindgen]
pub fn own_state_stem(slot: i32) -> Option<String> {
    own_core_states_json::own_state_stem(slot)
}

/// Sidecar JSON of a state of our own core (`facts_json`: `OwnStateFacts`).
#[wasm_bindgen]
pub fn own_state_sidecar(facts_json: &str, state: &[u8]) -> Result<String, JsError> {
    let facts = serde_json::from_str(facts_json).map_err(js_err)?;
    Ok(own_core_states_json::own_state_sidecar(facts, state))
}

/// What the `.state` file of our own core's `state` holds.
#[wasm_bindgen]
pub fn own_state_file(state: &[u8]) -> Vec<u8> {
    own_core_states_json::own_state_file(state)
}

/// The state in a `.state` file of our own core; `undefined` = damaged or too large.
#[wasm_bindgen]
pub fn own_state_of_file(file: Vec<u8>, core_id: &str) -> Option<Vec<u8>> {
    own_core_states_json::own_state_of_file(file, core_id)
}

/// Why our own core cannot load a state with this sidecar; `undefined` = it can.
#[wasm_bindgen]
pub fn own_state_refusal(sidecar_json: &str, core_name: &str) -> Option<String> {
    own_core_states_json::own_state_refusal(sidecar_json, core_name)
}

/// Copies to make in a save folder before a core starts (JSON `CoreSwitchPlan` or null).
#[wasm_bindgen]
pub fn core_switch_plan(
    names: Vec<String>,
    core_id: &str,
    standard_core_id: &str,
    other_core_ids: Vec<String>,
) -> String {
    own_core_states_json::core_switch_plan_json(&names, core_id, standard_core_id, &other_core_ids)
}

/// Per-game file names shared with the desktop (JSON `DataFileNames`).
#[wasm_bindgen]
pub fn data_file_names() -> Result<String, JsError> {
    to_json(&web_play_json::DATA_FILE_NAMES)
}

/// Whether this is the file name of a memory card that is named after its game.
#[wasm_bindgen]
pub fn is_card_file_name(name: &str) -> bool {
    ipc_protocol::is_card_file_name(name)
}

/// The save on a memory stick that a file belongs to; `undefined` if to none.
#[wasm_bindgen]
pub fn stick_save_key(path: &str) -> Option<String> {
    web_play_json::stick_save_key(path)
}

/// Name of the copy of a file on a memory stick before another core plays; `undefined` if it
/// is no part of a complete save.
#[wasm_bindgen]
pub fn stick_copy_name(path: &str, core_id: &str) -> Option<String> {
    web_play_json::stick_copy_name(path, core_id)
}

/// The save (as in `stick_save_key`) that such a copy belongs to; `undefined` if to none.
#[wasm_bindgen]
pub fn save_of_stick_copy(name: &str, core_id: &str) -> Option<String> {
    web_play_json::save_of_stick_copy(name, core_id)
}

/// File name of a web pending play session (`<started ms>-web.json`).
#[wasm_bindgen]
pub fn web_pending_session_file_name(started_unix_ms: f64) -> String {
    web_play_json::web_pending_session_file_name(started_unix_ms as u64)
}

/// Pending play-session JSON for the desktop import (`sessions/pending/`).
#[wasm_bindgen]
pub fn web_pending_session_json(
    rom_path: &str,
    started_at: f64,
    play_seconds: f64,
    content_sha1: &str,
) -> String {
    web_play_json::web_pending_session_json(
        rom_path,
        started_at as i64,
        play_seconds as u64,
        content_sha1,
    )
}

#[wasm_bindgen]
pub fn crc32(bytes: &[u8]) -> u32 {
    naming_json::crc32(bytes)
}

/// Resolved known values + warnings (JSON) of layer texts, lowest first.
#[wasm_bindgen]
pub fn config_resolve(
    system: Option<String>,
    global: Option<String>,
    system_layer: Option<String>,
    core: Option<String>,
    game: Option<String>,
) -> Result<String, JsError> {
    let view = config_json::resolve(system.as_deref(), &[global, system_layer, core, game]);
    to_json(&view)
}

/// Known values one layer text sets (JSON object, dotted keys).
#[wasm_bindgen]
pub fn config_layer_values(text: Option<String>) -> Result<String, JsError> {
    to_json(&config_json::layer_values(text.as_deref()).map_err(js_err)?)
}

/// New layer text after `edits_json` (`[{key, value|null}]`); all or nothing.
#[wasm_bindgen]
pub fn config_set_values(text: Option<String>, edits_json: &str) -> Result<String, JsError> {
    let edits: Vec<config_json::KeyEdit> = serde_json::from_str(edits_json).map_err(js_err)?;
    config_json::set_values(text.as_deref(), &edits).map_err(js_err)
}
