//! The folder a core keeps the save files in that it writes by itself, during play and as
//! soon as it closes (memory card 2 of the PS1 cores, Handy's EEPROM): the game's own one,
//! or an empty one that goes away with the session.

use std::path::{Path, PathBuf};

use anyhow::Context;
use tempfile::TempDir;

pub enum CoreSaveDir {
    Game(PathBuf),
    /// `--print-config` plays nothing, netplay guests and spectators play on the host's
    /// saves: nothing of theirs may be read or written.
    Empty(TempDir),
}

impl CoreSaveDir {
    /// `own_saves`: the session plays on the saves in `game_dir`.
    pub fn new(own_saves: bool, game_dir: &Path) -> anyhow::Result<Self> {
        if own_saves {
            return Ok(Self::Game(game_dir.to_path_buf()));
        }
        let empty = tempfile::Builder::new()
            .prefix("nostyra-no-saves-")
            .tempdir()
            .context("cannot create a temporary folder")?;
        Ok(Self::Empty(empty))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Game(dir) => dir,
            Self::Empty(dir) => dir.path(),
        }
    }
}
