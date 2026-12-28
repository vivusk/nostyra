//! The guest's core: the host's core in each state it can have on this device, and a
//! session that ignores the core chosen in Settings.

use system_catalog::{NOSTYRA_GBA, NOSTYRA_SNES};

use super::*;
use crate::commands::core_resolution::tests::scratch;
use crate::commands::core_resolution::CoreFallbackReason;

const HERE: &str = "2.0.0";

fn hint(core_id: &str, core_version: &str) -> GameHint {
    GameHint {
        content_sha1: "ab".repeat(20),
        title: "Super Game".into(),
        system: "snes".into(),
        core_id: core_id.into(),
        core_version: core_version.into(),
    }
}

/// The host's core for a local SNES game; `present`: this device has its library.
fn join(core_id: &str, version: &str, present: bool) -> CommandResult<&'static CoreSpec> {
    host_core_with(
        &hint(core_id, version),
        "snes",
        |_| present.then(|| PathBuf::from("core")),
        |_| Ok(Some(HERE.into())),
    )
}

fn refusal(core_id: &str, version: &str, present: bool) -> (&'static str, String) {
    let err = join(core_id, version, present).unwrap_err();
    (err.kind, err.message)
}

#[test]
fn a_host_core_that_is_here_plays() {
    // The system's standard core and another one, downloaded or shipped with the app.
    assert_eq!(join("snes9x", "1.62", true).unwrap().id, "snes9x");
    assert_eq!(join("nostyra_snes", HERE, true).unwrap(), &NOSTYRA_SNES);
    // The handshake, not this check, compares versions of downloaded cores.
    assert_eq!(join("snes9x", "", true).unwrap().id, "snes9x");
}

#[test]
fn a_downloadable_core_that_is_not_installed_is_offered() {
    let err = join("snes9x", "1.62", false).unwrap_err();
    assert_eq!((err.kind, err.core_id), ("core_missing", Some("snes9x")));
    assert_eq!(
        err.message,
        "The host plays with Snes9x. Install it from Settings → Emulator cores, then join again."
    );
}

#[test]
fn a_core_this_device_cannot_use_is_named() {
    let text = |name: &str| {
        let message = format!("The host plays with {name}. This device cannot use that core.");
        (NETPLAY_ERROR_KIND, message)
    };
    // Unknown here, plays another system, not in this copy of the app.
    assert_eq!(refusal("nostyra_x", HERE, true), text("nostyra_x"));
    let gba = NOSTYRA_GBA.display_name;
    assert_eq!(refusal("nostyra_gba", HERE, true), text(gba));
    let snes = NOSTYRA_SNES.display_name;
    assert_eq!(refusal("nostyra_snes", HERE, false), text(snes));
}

#[test]
fn a_bundled_core_of_another_app_version_names_both_versions() {
    assert_eq!(
        refusal("nostyra_snes", "1.9.0", true),
        (
            NETPLAY_ERROR_KIND,
            "The host uses Nostyra SNES 1.9.0, this device has 2.0.0. \
             Install the same Nostyra version on both devices."
                .into()
        )
    );
}

#[test]
fn a_guest_session_ignores_the_choice_and_leaves_it_alone() {
    let (data, cores) = (scratch(), scratch());
    let snes9x = system_catalog::core("snes9x").unwrap();
    let file = core_manager::current_platform_core_source("snes9x")
        .unwrap()
        .library_file_name;
    std::fs::write(cores.path().join(file), b"stub").unwrap();
    let choice = data.path().join("config/core-choices/snes.json");
    // One choice this device could honour or not, one it never can.
    for chosen in ["nostyra_snes", "from_a_newer_version"] {
        config_layers::write_core_choice(data.path(), "snes", chosen).unwrap();
        let before = std::fs::read(&choice).unwrap();
        let (guest, library) =
            session_core(Some(snes9x), data.path(), cores.path(), "snes").unwrap();
        assert_eq!(guest.core.id, "snes9x");
        assert_eq!(guest.fallback, None, "no fallback notice for {chosen}");
        assert!(library.starts_with(cores.path()));
        assert_eq!(std::fs::read(&choice).unwrap(), before);
    }
    // The same device outside a room: the choice is read again.
    let (own, _) = session_core(None, data.path(), cores.path(), "snes").unwrap();
    assert_eq!(own.fallback.unwrap().reason, CoreFallbackReason::Unknown);
}
