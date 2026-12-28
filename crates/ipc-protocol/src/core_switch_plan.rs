//! Which files [`backup_before_core_switch`](crate::backup_before_core_switch) copies, from
//! the names in the save folder alone: the web edition follows the same rule with other
//! file functions. The saves on a memory stick are not among them: they lie deeper and are
//! copied as a whole (`memory_stick_backup`).

use serde::Serialize;

use crate::shared_data_paths::{
    is_card_file_name, CONTENT_EEPROM_FILE_NAME, OWN_CLOCK_FILE_NAME, OWN_GAMECUBE_CARD_FILE_NAME,
    OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME, RTC_FILE_NAME, SECOND_CARD_FILE_NAME,
    SRAM_FILE_NAME,
};

const SAVE_FILES: [&str; 8] = [
    SRAM_FILE_NAME,
    RTC_FILE_NAME,
    OWN_CLOCK_FILE_NAME,
    CONTENT_EEPROM_FILE_NAME,
    SECOND_CARD_FILE_NAME,
    OWN_GAMECUBE_CARD_FILE_NAME,
    OWN_WII_SAVES_FILE_NAME,
    OWN_PS2_CARD_FILE_NAME,
];
/// Files a core names after the ROM.
const SAVE_ENDINGS: [&str; 2] = [".eeprom128", ".eeprom256"];
/// Stands in for the copies when the game had no save yet or none could be copied: it
/// still tells the standard core, when the player returns to it, that another core has
/// played.
const NO_SAVE: &str = "no-save";

/// The copies to make before a core starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreSwitchPlan {
    /// File and name of its copy.
    pub copies: Vec<(String, String)>,
    /// Empty file to write if this is the first start and there is nothing to copy.
    pub marker: String,
    /// The core has not been started with this game since another one could play it.
    pub first_start: bool,
}

/// `None` when nothing is to be done; see
/// [`backup_before_core_switch`](crate::backup_before_core_switch) for the rule. `names`:
/// the files in the game's save folder.
pub fn plan_core_switch_backup(
    names: &[String],
    core_id: &str,
    standard_core_id: &str,
    other_core_ids: &[&str],
    account: Option<&str>,
) -> Option<CoreSwitchPlan> {
    let played = |id: &str, account: Option<&str>| {
        let suffix = copy_suffix(id, account);
        names.iter().any(|name| name.ends_with(&suffix))
    };
    let mut others = other_core_ids.iter();
    if core_id == standard_core_id && !others.any(|id| played(id, account) || played(id, None)) {
        return None;
    }
    let suffix = copy_suffix(core_id, account);
    let copies = names
        .iter()
        .filter(|name| is_save_file(name))
        .map(|name| (name.clone(), format!("{name}{suffix}")))
        .filter(|(_, copy)| !names.contains(copy))
        .collect();
    Some(CoreSwitchPlan {
        copies,
        marker: format!("{NO_SAVE}{suffix}"),
        first_start: !played(core_id, account),
    })
}

/// At the end of the name of every copy for this core and account.
pub fn copy_suffix(core_id: &str, account: Option<&str>) -> String {
    match account {
        Some(account) => format!(".before-import-{core_id}-{account}"),
        None => format!(".before-import-{core_id}"),
    }
}

fn is_save_file(name: &str) -> bool {
    SAVE_FILES.contains(&name)
        || is_card_file_name(name)
        || (!name.starts_with('.') && SAVE_ENDINGS.iter().any(|end| name.ends_with(end)))
}
