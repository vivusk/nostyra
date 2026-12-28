//! The message a mobile game shows when it starts: patches, a changed default core, and a
//! chosen core this device does not have.

use crate::commands::core_resolution::CoreResolution;
use crate::core_fallback_notice::{take_notice, SeenCoreFallbacks};

/// All messages for this launch, one per line. A core that is not available is only
/// mentioned once per system in one run of the app (`seen`).
pub fn launch_notice(
    patch: Option<String>,
    core_change: Option<&str>,
    seen: &mut SeenCoreFallbacks,
    system_id: &str,
    resolution: &CoreResolution,
) -> Option<String> {
    let fallback = take_notice(seen, system_id, resolution).map(|notice| {
        format!(
            "{} is not available on this device. Playing with {} instead. Its save states are kept.",
            notice.wanted_name, notice.used_name
        )
    });
    let lines = [patch, core_change.map(str::to_owned), fallback];
    let lines: Vec<String> = lines.into_iter().flatten().collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile_platform_catalog::chosen_mobile_core;
    use system_catalog::{default_core_for_system, NOSTYRA_NES};

    #[test]
    fn mobile_fallback_notice_once_per_system_and_core() {
        let data = tempfile::tempdir().unwrap();
        let choose = |system, core| config_layers::write_core_choice(data.path(), system, core);
        choose("snes", "from_newer").unwrap();
        choose("gb", "from_newer").unwrap();
        choose("nes", NOSTYRA_NES.id).unwrap();
        let resolve = |system| chosen_mobile_core(data.path(), system).unwrap();
        let name = |system| default_core_for_system(system).unwrap().display_name;
        let text = |system| {
            format!(
                "from_newer is not available on this device. Playing with {} instead. Its save states are kept.",
                name(system)
            )
        };
        let mut seen = SeenCoreFallbacks::new();
        let patch = || Some("Patched.".to_owned());

        let first = launch_notice(
            patch(),
            Some("Core changed."),
            &mut seen,
            "snes",
            &resolve("snes"),
        );
        assert_eq!(
            first.unwrap(),
            format!("Patched.\nCore changed.\n{}", text("snes"))
        );
        let again = launch_notice(patch(), None, &mut seen, "snes", &resolve("snes"));
        assert_eq!(again.as_deref(), Some("Patched."), "told once");
        let again = launch_notice(None, None, &mut seen, "snes", &resolve("snes"));
        assert_eq!(again, None);
        let other = launch_notice(None, None, &mut seen, "gb", &resolve("gb"));
        assert_eq!(other, Some(text("gb")), "another system is news");
        choose("snes", "from_even_newer").unwrap();
        let other = launch_notice(None, None, &mut seen, "snes", &resolve("snes")).unwrap();
        assert!(other.starts_with("from_even_newer is not available"));
        // A core this app ships plays without a word.
        let own = launch_notice(
            None,
            Some("Core changed."),
            &mut seen,
            "nes",
            &resolve("nes"),
        );
        assert_eq!(own.as_deref(), Some("Core changed."));
    }
}
