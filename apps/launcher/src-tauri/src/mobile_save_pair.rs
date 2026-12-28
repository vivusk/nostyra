//! The in-game saves of one game as `mobile_account_saves` keeps them for an account
//! while another one uses the shared folder.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mobile_save_checkpoint::{
    checkpoint, is_mirror_name, modified_ms, read_optional, SaveFile,
};

/// One account's in-game saves of a game whose folder the accounts share.
#[derive(Serialize, Deserialize)]
pub struct SavePair {
    sram: Option<Vec<u8>>,
    rtc: Option<Vec<u8>>,
    #[serde(default)]
    sram_modified_ms: Option<u64>,
    /// The files only our cores know ([`is_extra`]), all of them: another account's are
    /// removed on restore. `None`: written by an app version that did not look.
    #[serde(default)]
    extra: Option<Vec<ExtraFile>>,
}

#[derive(Serialize, Deserialize)]
struct ExtraFile {
    name: String,
    bytes: Vec<u8>,
    modified_ms: Option<u64>,
}

/// The clock of our SNES core, the files that our GameCube and PlayStation 2 cores save in,
/// the mirrors of battery RAM, and memory cards named after the game.
fn is_extra(name: &str) -> bool {
    [
        ipc_protocol::OWN_CLOCK_FILE_NAME,
        ipc_protocol::OWN_GAMECUBE_CARD_FILE_NAME,
        ipc_protocol::OWN_WII_SAVES_FILE_NAME,
        ipc_protocol::OWN_PS2_CARD_FILE_NAME,
    ]
    .contains(&name)
        || is_mirror_name(name)
        || ipc_protocol::is_card_file_name(name)
}

impl SavePair {
    pub fn capture(dir: &Path) -> io::Result<Self> {
        let sram = dir.join(ipc_protocol::SRAM_FILE_NAME);
        let mut extra = Vec::new();
        for name in extra_names(dir)? {
            let path = dir.join(&name);
            extra.push(ExtraFile {
                bytes: fs::read(&path)?,
                modified_ms: modified_ms(&path),
                name,
            });
        }
        Ok(Self {
            sram_modified_ms: modified_ms(&sram),
            sram: read_optional(&sram)?,
            rtc: read_optional(&dir.join(ipc_protocol::RTC_FILE_NAME))?,
            extra: Some(extra),
        })
    }

    /// Makes `dir` hold exactly these saves.
    pub fn restore(&self, dir: &Path, journal: &Path) -> io::Result<()> {
        let file = |name, bytes, modified_ms| SaveFile {
            name,
            bytes,
            modified_ms,
        };
        let mut files = vec![
            file(
                ipc_protocol::SRAM_FILE_NAME,
                self.sram.as_deref(),
                self.sram_modified_ms,
            ),
            file(ipc_protocol::RTC_FILE_NAME, self.rtc.as_deref(), None),
        ];
        let present = extra_names(dir)?;
        if let Some(extra) = &self.extra {
            // Those of the other account, which are in its own snapshot.
            let foreign = present
                .iter()
                .filter(|name| !extra.iter().any(|kept| kept.name == **name));
            files.extend(foreign.map(|name| file(name.as_str(), None, None)));
            files.extend(
                extra
                    .iter()
                    .map(|kept| file(&kept.name, Some(&kept.bytes), kept.modified_ms)),
            );
        }
        checkpoint(dir, journal, &files)
    }
}

/// Names of the [`is_extra`] files in `dir`, sorted (a missing folder has none).
fn extra_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().into_string().ok();
        if let Some(name) = name.filter(|name| is_extra(name)) {
            if entry.file_type()?.is_file() {
                names.push(name);
            }
        }
    }
    names.sort();
    Ok(names)
}
