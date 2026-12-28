//! `system-info.txt` of a bug report: Nostyra version, OS version, data-folder kind,
//! the installed cores with their versions, and the systems set to another core. No
//! paths or account data (the logs beside it already show what a maintainer needs).
//! The GPU is not listed: the launcher never opens one; the runner logs its adapter in
//! each game session log.

use std::path::Path;
use std::process::Command;

use crate::app_state::AppState;
use crate::commands::core_resolution::{available_core, core_version};

/// Facts written to `system-info.txt` (gathered separately so the text is testable).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SystemInfoFacts {
    pub os_version: Option<String>,
    /// "portable", "default" or "custom".
    pub data_folder_kind: &'static str,
    /// Installed and bundled cores: display name and version (`None` = placed by hand).
    pub cores: Vec<(String, Option<String>)>,
    /// Systems set to another core than their default: system id and stored core id.
    pub core_choices: Vec<(&'static str, String)>,
}

/// Collects the facts from the running launcher (spawns `ver` on Windows).
pub fn gather_system_info(state: &AppState) -> SystemInfoFacts {
    let db = state.db();
    let cores = system_catalog::CORES
        .into_iter()
        .filter(|core| available_core(core, &state.paths.cores_dir).is_some())
        .map(|core| {
            let version = core_version(&db, core).ok().flatten();
            (core.display_name.to_string(), version)
        })
        .collect();
    SystemInfoFacts {
        os_version: os_version(),
        data_folder_kind: data_folder_kind(&state.paths.data_root),
        cores,
        core_choices: changed_core_choices(&state.paths.data_root),
    }
}

/// Stored core choices other than the system's default core, in display order (also
/// one that cannot be used here: that is what a maintainer wants to see).
fn changed_core_choices(data_root: &Path) -> Vec<(&'static str, String)> {
    system_catalog::DISPLAY_ORDER
        .iter()
        .filter_map(|system| {
            let core_id = config_layers::read_core_choice(data_root, system.id)?;
            let default = system_catalog::default_core_for_system(system.id)?;
            (core_id != default.id).then_some((system.id, core_id))
        })
        .collect()
}

/// The text of `system-info.txt`.
pub fn system_info_text(facts: &SystemInfoFacts) -> String {
    let mut text = format!(
        "Nostyra version: {}\nOS: {}\nOS version: {}\nArchitecture: {}\nData folder: {}\nCreated: {}\n\nInstalled cores:\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        facts.os_version.as_deref().unwrap_or("unknown"),
        std::env::consts::ARCH,
        facts.data_folder_kind,
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z"),
    );
    if facts.cores.is_empty() {
        text.push_str("- none\n");
    }
    for (name, version) in &facts.cores {
        let version = version.as_deref().unwrap_or("version unknown");
        text.push_str(&format!("- {name}: {version}\n"));
    }
    if !facts.core_choices.is_empty() {
        text.push_str("\nCores chosen instead of the default:\n");
    }
    for (system, core_id) in &facts.core_choices {
        text.push_str(&format!("- {system}: {core_id}\n"));
    }
    text
}

/// Portable copy, the per-user default, or a folder chosen in Settings.
fn data_folder_kind(data_root: &Path) -> &'static str {
    if ipc_protocol::default_data_root().as_deref() != Some(data_root) {
        "custom"
    } else if ipc_protocol::portable_dir().is_some() {
        "portable"
    } else {
        "default"
    }
}

/// `Microsoft Windows [Version 10.0.26200.…]` from `cmd /C ver` (no console window);
/// `uname -sr` elsewhere. `None` when the command fails.
fn os_version() -> Option<String> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new("cmd");
        command.args(["/C", "ver"]).creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("uname");
        command.arg("-sr");
        command
    };
    let output = command.output().ok().filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_lists_version_os_data_folder_and_cores() {
        let facts = SystemInfoFacts {
            os_version: Some("Microsoft Windows [Version 10.0.26200.1]".into()),
            data_folder_kind: "portable",
            cores: vec![
                ("Snes9x".into(), Some("1.63".into())),
                ("Mesen".into(), None),
            ],
            core_choices: vec![("snes", "nostyra_snes".into())],
        };
        let text = system_info_text(&facts);
        assert!(text.contains(&format!("Nostyra version: {}\n", env!("CARGO_PKG_VERSION"))));
        assert!(text.contains("OS version: Microsoft Windows [Version 10.0.26200.1]\n"));
        assert!(text.contains("Data folder: portable\n"));
        assert!(
            text.contains("- Snes9x: 1.63\n- Mesen: version unknown\n"),
            "{text}"
        );
        assert!(
            text.ends_with("\nCores chosen instead of the default:\n- snes: nostyra_snes\n"),
            "{text}"
        );
        let empty = system_info_text(&SystemInfoFacts::default());
        assert!(empty.contains("OS version: unknown") && empty.contains("- none"));
        assert!(!empty.contains("Cores chosen"));
    }

    #[test]
    fn only_choices_other_than_the_default_core_are_listed() {
        let temp = tempfile::Builder::new()
            .prefix("nostyra-report-cores-")
            .tempdir()
            .unwrap();
        let root = temp.path();
        assert!(changed_core_choices(root).is_empty());
        let choose = |system, core| config_layers::write_core_choice(root, system, core).unwrap();
        choose("snes", "snes9x");
        choose("nes", "nostyra_nes");
        choose("gba", "from_a_newer_version");
        let mut choices = changed_core_choices(root);
        choices.sort();
        assert_eq!(
            choices,
            [
                ("gba", "from_a_newer_version".to_owned()),
                ("snes", "snes9x".to_owned())
            ]
        );
    }

    #[test]
    fn os_version_is_known_on_this_pc() {
        assert!(os_version().is_some_and(|v| !v.is_empty()));
    }
}
