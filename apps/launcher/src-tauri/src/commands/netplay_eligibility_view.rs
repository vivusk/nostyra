//! Registry-only netplay eligibility (F12: the runner repeats it with the loaded
//! core's quirks) and what the Detail page shows about Play online.

use std::path::PathBuf;

use netplay_session::room_api_client::offline_from_env;
use serde::Serialize;
use system_catalog::{
    cores_for_system, netplay_eligibility, netplay_max_players, CoreSpec, NetplaySupport,
};

use crate::command_error::{CommandError, CommandResult};
use crate::commands::core_resolution::is_usable_in;
use crate::commands::netplay_room_api::NETPLAY_ERROR_KIND;

/// Registry-only eligibility of `spec` (no loaded-core quirks yet).
pub fn registry_precheck(spec: &CoreSpec, platform_id: &str) -> CommandResult<NetplaySupport> {
    netplay_eligibility(spec, spec.savestates, None).map_err(|_| {
        let system = system_catalog::system(platform_id).map_or(platform_id, |s| s.short_label);
        CommandError::new(
            NETPLAY_ERROR_KIND,
            format!("{system} games cannot be played online."),
        )
    })
}

/// Largest room the host may open (the server takes 2..=4; one-pad systems: 2).
pub fn room_player_cap(spec: &CoreSpec, platform_id: &str) -> u8 {
    netplay_max_players(spec, platform_id).clamp(2, 4)
}

/// Play online facts of a game for the Detail page (registry only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetplayGameView {
    /// Hosting, with the core that plays the game here: `"yes"`, `"experimental"` (badge +
    /// warning) or `"no"`.
    pub support: &'static str,
    /// Joining, on the host's core: the best `support` of the system's cores that this
    /// device can use, whichever is chosen.
    pub join_support: &'static str,
    /// Largest room the host may open (2..=4).
    pub max_players: u8,
    /// `NOSTYRA_OFFLINE=1`: the menu shows disabled with a reason.
    pub offline: bool,
}

/// [`NetplayGameView`] of a game of `platform_id` that `core` plays (`None` for a
/// platform outside the registry); `bundled_dirs`: the folders of the bundled cores.
pub fn netplay_support_of(
    core: Option<&CoreSpec>,
    platform_id: &str,
    bundled_dirs: &[PathBuf],
) -> NetplayGameView {
    let support = |spec: &CoreSpec| match registry_precheck(spec, platform_id) {
        Ok(NetplaySupport::Yes) => "yes",
        Ok(NetplaySupport::Experimental) => "experimental",
        _ => "no",
    };
    let joinable: Vec<_> = cores_for_system(platform_id)
        .into_iter()
        .filter(|spec| is_usable_in(bundled_dirs, spec))
        .map(support)
        .collect();
    let join_support = ["yes", "experimental"]
        .into_iter()
        .find(|level| joinable.contains(level));
    NetplayGameView {
        support: core.map_or("no", support),
        join_support: join_support.unwrap_or("no"),
        max_players: core.map_or(2, |spec| room_player_cap(spec, platform_id)),
        offline: offline_from_env(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::core_resolution::tests::{add_library, scratch};

    #[test]
    fn registry_precheck_and_dto_labels() {
        let snes = system_catalog::standard_core_for_system("snes").unwrap();
        assert_eq!(
            registry_precheck(snes, "snes").unwrap(),
            NetplaySupport::Yes
        );
        let nds = system_catalog::standard_core_for_system("nds").unwrap();
        let err = registry_precheck(nds, "nds").unwrap_err();
        assert_eq!(err.kind, NETPLAY_ERROR_KIND);
        assert!(
            err.message.contains("cannot be played online"),
            "{}",
            err.message
        );
        let view = |id: &str| {
            let view = netplay_support_of(system_catalog::standard_core_for_system(id), id, &[]);
            (view.support, view.max_players)
        };
        assert_eq!(view("nds").0, "no");
        assert_eq!(view("snes"), ("yes", 4));
        assert_eq!(view("psx").0, "experimental");
        assert_eq!(view("gba"), ("yes", 2), "one pad: smallest room");
        assert_eq!(view("no-such-system"), ("no", 2));
        // The core that plays decides, not the system's standard core.
        let own = netplay_support_of(Some(&system_catalog::NOSTYRA_SNES), "snes", &[]);
        let expected = match system_catalog::NOSTYRA_SNES.netplay {
            NetplaySupport::Yes => "yes",
            NetplaySupport::Experimental => "experimental",
            NetplaySupport::No => "no",
        };
        assert_eq!(own.support, expected);
    }

    #[test]
    fn a_game_can_be_joined_when_another_core_of_its_system_plays_online() {
        let cores = scratch();
        add_library(cores.path(), &system_catalog::NOSTYRA_LYNX);
        let with_ours = [cores.path().to_path_buf()];
        // (hosting, joining) with the system's standard core.
        let view = |id: &str, dirs: &[PathBuf]| {
            let view = netplay_support_of(system_catalog::standard_core_for_system(id), id, dirs);
            (view.support, view.join_support)
        };
        assert_eq!(view("lynx", &with_ours), ("no", "experimental"));
        assert_eq!(view("lynx", &[]), ("no", "no"), "our core is not here");
        assert_eq!(view("nds", &with_ours), ("no", "no"));
        assert_eq!(view("no-such-system", &with_ours), ("no", "no"));
        // An Experimental core chosen here still joins a room of the standard core.
        let own = netplay_support_of(Some(&system_catalog::NOSTYRA_SNES), "snes", &[]);
        assert_eq!(own.join_support, "yes");
    }
}
