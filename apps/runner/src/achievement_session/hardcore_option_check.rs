//! Core options vs hardcore (M15 phase 04): at session start every option the host
//! answers (registry fixed options, the BIOS switch, hidden `--core-option`) is
//! checked with `achievements::is_option_disallowed` (rcheevos' table by the core's
//! `library_name` + the registry's `hardcore_required_options`); a required option
//! the host does not answer counts too (the core default may not be the required
//! value). Any hit drops the session to softcore.

use achievements::is_option_disallowed;
use system_catalog::CoreSpec;

/// The first option hardcore does not allow, as `key=value` (`key unset` for a
/// required option missing from `options`); `None` when all pass.
pub(super) fn disallowed_option(
    library_name: &str,
    core: &CoreSpec,
    options: &[(String, String)],
) -> Option<String> {
    let answered = |key: &str| options.iter().any(|(k, _)| k == key);
    if let Some((key, _)) = core
        .hardcore_required_options
        .iter()
        .find(|(key, _)| !answered(key))
    {
        return Some(format!("{key} unset"));
    }
    options
        .iter()
        .find(|(key, value)| is_option_disallowed(library_name, core, key, value))
        .map(|(key, value)| format!("{key}={value}"))
}

#[cfg(test)]
mod tests {
    use system_catalog::{MELONDS_DS, MESEN, SNES9X};

    use super::*;
    use crate::runner_core_options::resolve;

    fn option(key: &str, value: &str) -> Vec<(String, String)> {
        vec![(key.to_owned(), value.to_owned())]
    }

    #[test]
    fn shipped_options_pass_and_injected_cheats_fail() {
        let core = &SNES9X;
        assert_eq!(disallowed_option("Snes9x", core, &resolve(core, &[])), None);
        let pal = resolve(core, &option("snes9x_region", "pal"));
        assert_eq!(
            disallowed_option("Snes9x", core, &pal).as_deref(),
            Some("snes9x_region=pal")
        );
        let dendy = resolve(&MESEN, &option("mesen_region", "Dendy"));
        assert!(disallowed_option("Mesen", &MESEN, &dendy).is_some());
    }

    #[test]
    fn melonds_ds_is_forced_to_ds_mode_by_the_registry() {
        let core = &MELONDS_DS;
        let key = core.hardcore_required_options[0].0;
        let shipped = resolve(core, &[]);
        assert!(
            shipped.iter().any(|(k, v)| k == key && v == "ds"),
            "registry forces DS mode: {shipped:?}"
        );
        assert_eq!(disallowed_option("melonDS DS", core, &shipped), None);
        let dsi = resolve(core, &option(key, "dsi"));
        assert_eq!(
            disallowed_option("melonDS DS", core, &dsi),
            Some(format!("{key}=dsi"))
        );
        assert_eq!(
            disallowed_option("melonDS DS", core, &[]),
            Some(format!("{key} unset"))
        );
    }
}
