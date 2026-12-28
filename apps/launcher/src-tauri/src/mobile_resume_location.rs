//! Where a mobile session keeps the save files and states of a game: the desktop files in
//! the save folder, or the private container folder of a core whose states only this
//! device can load. Accounts share the save folder of most systems, not of all
//! (`uses_android_account_save_dir`).

use std::path::{Path, PathBuf};

use system_catalog::{mobile_core_shares_states, CoreSpec};

use crate::cloud_unit_guard::{mobile_save_dir, uses_android_account_save_dir};
use crate::commands::game_data_target::GameDataTarget;

/// Folder of all private states.
const CONTAINERS: &str = "android-states";
/// Account name of a device without a cloud save owner.
pub const LOCAL_ACCOUNT: &str = "local";

/// Where Continue finds the resume point of a core.
#[derive(Debug, PartialEq, Eq)]
pub enum ResumeLocation {
    /// `<prefix>auto.*` in the folder that also holds the in-game save.
    Files(PathBuf),
    /// `auto.state` in the private container folder.
    Container(PathBuf),
}

impl ResumeLocation {
    /// The folder, which also holds the core's numbered states.
    pub fn into_folder(self) -> PathBuf {
        match self {
            Self::Files(dir) | Self::Container(dir) => dir,
        }
    }
}

/// `account` is only asked when the folder depends on it.
pub fn resume_location<E>(
    root: &Path,
    target: &GameDataTarget,
    core: &CoreSpec,
    account: impl FnOnce() -> Result<Option<String>, E>,
) -> Result<Option<ResumeLocation>, E> {
    if mobile_core_shares_states(core.id) {
        let dir = session_saves_dir(root, target, account)?;
        return Ok(dir.map(ResumeLocation::Files));
    }
    let account = account()?;
    let account = account.as_deref().unwrap_or(LOCAL_ACCOUNT);
    let dir = private_state_dir(root, target, account);
    Ok(Some(ResumeLocation::Container(dir)))
}

/// The save folder a session of `target` gets (`None`: the game has none).
pub fn session_saves_dir<E>(
    root: &Path,
    target: &GameDataTarget,
    account: impl FnOnce() -> Result<Option<String>, E>,
) -> Result<Option<PathBuf>, E> {
    let Some(dir) = target.saves_dir(root) else {
        return Ok(None);
    };
    if !uses_android_account_save_dir(&target.system) {
        return Ok(Some(dir));
    }
    let account = account()?;
    let account = account.as_deref().unwrap_or(LOCAL_ACCOUNT);
    Ok(Some(mobile_save_dir(dir, &target.system, account)))
}

/// The private container folder of `target`.
pub fn private_state_dir(root: &Path, target: &GameDataTarget, account: &str) -> PathBuf {
    root.join(CONTAINERS)
        .join(account)
        .join(&target.system)
        .join(&target.content_sha1)
}

/// The account in a path made by [`private_state_dir`]: a session is only given paths.
/// `None` for the local account and for any other path.
pub fn account_of_state_dir(states: &Path) -> Option<&str> {
    let account = states.parent()?.parent()?;
    if account.parent()?.file_name()? != CONTAINERS {
        return None;
    }
    let account = account.file_name()?.to_str()?;
    (account != LOCAL_ACCOUNT).then_some(account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::resume_point::{read_resume_point, ResumeWarning};
    use crate::commands::state_load_rule::StateLoadRule;
    use crate::mobile_shared_state_files as shared;
    use ipc_protocol::{StateSidecar, StateSlotId};
    use system_catalog::{standard_core_for_system, LYNX, NOSTYRA_LYNX, NOSTYRA_SNES, SNES};

    fn target(system: &str) -> GameDataTarget {
        GameDataTarget {
            system: system.into(),
            rom_path: "roms/Game.rom".into(),
            content_sha1: "aa11".into(),
            missing: false,
        }
    }

    fn account(name: Option<&str>) -> Result<Option<String>, ()> {
        Ok(name.map(str::to_owned))
    }

    #[test]
    fn mobile_lynx_resume_reads_the_account_folder() {
        let root = tempfile::tempdir().unwrap();
        let game = target(LYNX.id);
        let rule = StateLoadRule::for_core(&NOSTYRA_LYNX, None, None);
        for (name, eeprom) in [(None, b"first"), (Some("owner-a"), b"other")] {
            // Written by the session into the folder `start` gives it.
            let folder = game.saves_dir(root.path()).unwrap();
            let folder = mobile_save_dir(folder, LYNX.id, name.unwrap_or(LOCAL_ACCOUNT));
            let state = name.unwrap_or("nobody").as_bytes();
            let sidecar = StateSidecar {
                core_name: "nostyra_lynx".into(),
                created_at: state.len() as u64,
                sram_crc32: Some(crc32fast::hash(eeprom)),
                state_len: Some(state.len() as u64),
                state_crc32: Some(crc32fast::hash(state)),
                ..StateSidecar::default()
            };
            let prefix = NOSTYRA_LYNX.state_stem_prefix;
            shared::write(&folder, prefix, StateSlotId::Auto, &sidecar, state).unwrap();
            std::fs::write(folder.join("content.eeprom"), eeprom).unwrap();

            let found = resume_location(root.path(), &game, &NOSTYRA_LYNX, || account(name));
            assert_eq!(found, Ok(Some(ResumeLocation::Files(folder.clone()))));
            let point = read_resume_point(&folder, None, &rule).unwrap();
            assert_eq!(point.created_at, state.len() as i64, "its own account");
            assert_eq!(point.warnings, []);
            // Handy, or another device through the cloud, went on from there.
            std::fs::write(folder.join("content.eeprom"), b"newer").unwrap();
            let point = read_resume_point(&folder, None, &rule).unwrap();
            assert_eq!(point.warnings, [ResumeWarning::SramNewer]);
        }
        let handy = standard_core_for_system(LYNX.id).unwrap();
        let found = resume_location(root.path(), &game, handy, || account(Some("owner-a")));
        let container = root.path().join("android-states/owner-a/lynx/aa11");
        assert_eq!(found, Ok(Some(ResumeLocation::Container(container))));
    }

    #[test]
    fn mobile_shared_folders_do_not_ask_for_the_account() {
        let (root, game) = (Path::new("data"), target(SNES.id));
        let folder = game.saves_dir(root).unwrap();
        for core in [standard_core_for_system(SNES.id).unwrap(), &NOSTYRA_SNES] {
            let found = resume_location(root, &game, core, || Err("not needed"));
            assert_eq!(found, Ok(Some(ResumeLocation::Files(folder.clone()))));
        }
        let lynx = target(LYNX.id);
        assert!(session_saves_dir(root, &lynx, || Err("needed")).is_err());
    }

    #[test]
    fn mobile_account_is_read_back_from_the_state_folder() {
        let dir = |account| private_state_dir(Path::new("/data"), &target("nes"), account);
        assert_eq!(account_of_state_dir(&dir("drive-01ab")), Some("drive-01ab"));
        assert_eq!(account_of_state_dir(&dir(LOCAL_ACCOUNT)), None);
        for other in ["", "/", "states", "/data/other/drive-01ab/nes/aa11"] {
            assert_eq!(account_of_state_dir(Path::new(other)), None, "{other}");
        }
    }
}
