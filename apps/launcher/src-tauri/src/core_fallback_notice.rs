//! Tells the user on Play that the core they chose cannot be used here and which core
//! plays instead: once per system and wanted core in one run of the app.

use std::collections::HashSet;

use serde::Serialize;

use crate::commands::core_resolution::{CoreFallbackReason, CoreResolution};

/// (system id, wanted core id) pairs already reported since the app started.
pub type SeenCoreFallbacks = HashSet<(String, String)>;

/// Payload of `app_events::CORE_FALLBACK_NOTICE`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreFallbackNotice {
    pub system_name: String,
    /// Name of the chosen core, or the stored id when this version does not know it.
    pub wanted_name: String,
    pub used_name: &'static str,
    pub reason: CoreFallbackReason,
}

/// The notice to show for `resolution`, or `None` without a fallback or when `seen`
/// already has it (it is added).
pub fn take_notice(
    seen: &mut SeenCoreFallbacks,
    system_id: &str,
    resolution: &CoreResolution,
) -> Option<CoreFallbackNotice> {
    let fallback = resolution.fallback.as_ref()?;
    if !seen.insert((system_id.to_owned(), fallback.wanted_id.clone())) {
        return None;
    }
    Some(CoreFallbackNotice {
        system_name: system_catalog::system(system_id)
            .map_or(system_id, |system| system.display_name)
            .to_owned(),
        wanted_name: fallback.wanted_label(),
        used_name: resolution.core.display_name,
        reason: fallback.reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::core_resolution::CoreFallback;
    use system_catalog::{standard_core_for_system, NOSTYRA_SNES};

    fn resolution(system: &str, wanted: Option<(&str, Option<&'static str>)>) -> CoreResolution {
        CoreResolution {
            core: standard_core_for_system(system).unwrap(),
            fallback: wanted.map(|(id, name)| CoreFallback {
                wanted_id: id.into(),
                wanted_name: name,
                reason: CoreFallbackReason::FileMissing,
            }),
        }
    }

    #[test]
    fn one_notice_per_system_and_wanted_core() {
        let mut seen = SeenCoreFallbacks::new();
        let own = Some((NOSTYRA_SNES.id, Some(NOSTYRA_SNES.display_name)));
        let notice = take_notice(&mut seen, "snes", &resolution("snes", own)).unwrap();
        assert_eq!(
            serde_json::to_value(&notice).unwrap(),
            serde_json::json!({
                "systemName": system_catalog::SNES.display_name,
                "wantedName": "Nostyra SNES",
                "usedName": "Snes9x",
                "reason": "file-missing",
            })
        );
        assert_eq!(
            take_notice(&mut seen, "snes", &resolution("snes", own)),
            None
        );
        // Another system or another wanted core is news again.
        assert!(take_notice(&mut seen, "nes", &resolution("nes", own)).is_some());
        let newer = resolution("snes", Some(("nostyra_snes2", None)));
        let notice = take_notice(&mut seen, "snes", &newer).unwrap();
        assert_eq!(notice.wanted_name, "nostyra_snes2");
    }

    #[test]
    fn no_fallback_no_notice() {
        let mut seen = SeenCoreFallbacks::new();
        assert_eq!(
            take_notice(&mut seen, "snes", &resolution("snes", None)),
            None
        );
        assert!(seen.is_empty());
    }
}
