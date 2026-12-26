//! Save-state layout on phones is chosen once per session.
use crate::{
    mobile_shared_state_files as shared,
    mobile_state_container::{self as legacy, MAX_STATE, SLOT_COUNT},
};
use ipc_protocol::{
    state_file, state_slot_file, StateSidecar, StateSlotId, MAX_STATE_SLOT, STATE_FILE_EXT,
};
use libretro_host::CoreSession;
use md5::{Digest, Md5};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub enum StateSlots {
    Shared {
        directory: PathBuf,
        /// `CoreSpec::state_stem_prefix`.
        prefix: &'static str,
        /// `CoreSpec::max_state_bytes`.
        max_bytes: usize,
        strict: bool,
        /// The core shows the save file it writes by itself (`CoreSpec::visible_save_file`),
        /// and uses the one on disk. One it cannot read never matches its memory.
        uses_save_file: bool,
        /// The core has memory cards named after the game (`CoreSpec::card_file_endings`).
        has_card_files: bool,
        notice: Option<String>,
    },
    Legacy {
        directory: PathBuf,
        content: String,
    },
}
impl StateSlots {
    /// `writes_core_files`: `GameSaves::writes_core_files`.
    pub fn open(
        id: &str,
        save: &Path,
        directory: PathBuf,
        rom: &Path,
        name: &str,
        writes_core_files: bool,
    ) -> io::Result<Self> {
        if system_catalog::mobile_core_shares_states(id) {
            let spec = system_catalog::core(id);
            let has_card_files = spec.is_some_and(|spec| !spec.card_file_endings.is_empty());
            return Ok(Self::Shared {
                directory: save.into(),
                prefix: spec.map_or("", |spec| spec.state_stem_prefix),
                max_bytes: spec
                    .and_then(|spec| usize::try_from(spec.max_state_bytes).ok())
                    .unwrap_or(MAX_STATE),
                strict: spec.is_some_and(|spec| spec.strict_state_version),
                uses_save_file: writes_core_files && !has_card_files,
                has_card_files,
                notice: legacy::notice_for_core(spec, &directory, name),
            });
        }
        let mut file = File::open(rom)?;
        let mut hasher = Md5::new();
        let mut buffer = [0; 32 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(Self::Legacy {
            directory,
            content: hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }

    fn directory(&self) -> &Path {
        match self {
            Self::Shared { directory, .. } | Self::Legacy { directory, .. } => directory,
        }
    }

    /// The picture file of a slot (-1 = resume point): the native screens take the whole
    /// path from here, so they never build a state file name themselves.
    pub fn thumbnail(&self, slot: i32) -> Option<PathBuf> {
        let slot = self.checked_slot(slot).ok()?;
        let prefix = match self {
            Self::Shared { prefix, .. } => prefix,
            Self::Legacy { .. } => "",
        };
        Some(shared::thumbnail(self.directory(), prefix, slot))
    }

    pub fn take_notice(&mut self) -> Option<String> {
        match self {
            Self::Shared { notice, .. } => notice.take(),
            _ => None,
        }
    }
    pub fn range(&self) -> (u8, u8) {
        match self {
            Self::Shared { .. } => (0, MAX_STATE_SLOT),
            Self::Legacy { .. } => (0, SLOT_COUNT),
        }
    }
    fn checked_slot(&self, slot: i32) -> Result<StateSlotId, String> {
        if slot == -1 {
            return Ok(StateSlotId::Auto);
        }
        let (first, last) = self.range();
        u8::try_from(slot)
            .ok()
            .filter(|s| (first..=last).contains(s))
            .map(StateSlotId::Numbered)
            .ok_or_else(|| format!("Choose a slot from {first} to {last}."))
    }
    pub fn occupied(&self) -> i32 {
        match self {
            Self::Shared {
                directory, prefix, ..
            } => shared::occupied(directory, prefix),
            Self::Legacy { directory, .. } => (0..=SLOT_COUNT)
                .filter(|slot| state_slot_file(directory, *slot, STATE_FILE_EXT).is_file())
                .fold(0, |mask, slot| mask | (1 << slot)),
        }
    }
    fn max_bytes(&self) -> usize {
        match self {
            Self::Shared { max_bytes, .. } => *max_bytes,
            Self::Legacy { .. } => MAX_STATE,
        }
    }
    pub fn save(&self, slot: i32, core: &mut CoreSession) -> Result<(), String> {
        let slot = self.checked_slot(slot)?;
        let bytes = core.serialize().map_err(|error| error.to_string())?;
        if bytes.is_empty() || bytes.len() > self.max_bytes() {
            return Err("Save state is empty or too large.".into());
        }
        let info = core.core_info();
        let mut sidecar = StateSidecar {
            core_name: info.name.clone(),
            core_version: info.version.clone(),

            state_len: Some(bytes.len() as u64),
            state_crc32: Some(crc32fast::hash(&bytes)),

            ..StateSidecar::default()
        };

        match self {
            Self::Shared {
                directory,
                prefix,
                uses_save_file,
                has_card_files,
                ..
            } => {
                sidecar.created_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                sidecar.sram_crc32 = core.save_ram_mut().map(|ram| crc32fast::hash(ram));
                if *uses_save_file {
                    sidecar.save_file_crc32 = core.save_file().map(crc32fast::hash);
                }
                if *has_card_files {
                    let cards = core.own_save_files().into_iter();
                    let crc = |(name, card): (String, &[u8])| (name, crc32fast::hash(card));
                    sidecar.card_files_crc32 = cards.map(crc).collect();
                }
                shared::write(directory, prefix, slot, &sidecar, &bytes)
            }
            Self::Legacy { directory, content } => {
                sidecar.content_tag = Some(content.clone());
                sidecar.build = Some("android".into());
                let path = state_file(directory, slot, STATE_FILE_EXT);
                let file = legacy::encode(&sidecar, &bytes)?;
                fs::create_dir_all(directory).map_err(|error| error.to_string())?;
                config_layers::write_atomically(&path, &file)
                    .map_err(|_| "Could not write the state file.".into())
            }
        }
    }
    pub fn load(&self, slot: i32, core: &mut CoreSession) -> Result<(), String> {
        let slot = self.checked_slot(slot)?;
        let info = core.core_info();
        let state = match self {
            Self::Shared {
                directory,
                prefix,
                max_bytes,
                strict,
                ..
            } => {
                let (header, state) = shared::read(directory, prefix, slot, *max_bytes)?;
                if header.core_name != info.name {
                    return Err(format!(
                        "This state was made with {}. This game now uses {}.",
                        header.core_name, info.name
                    ));
                }
                if let Some(reason) =
                    ipc_protocol::state_incompatibility(&header, *strict, Some(&info.version), None)
                {
                    return Err(reason.reason(&info.name));
                }
                state
            }
            Self::Legacy { directory, content } => {
                let (header, state) = legacy::read(
                    &state_file(directory, slot, STATE_FILE_EXT),
                    slot.to_string(),
                )?;
                if header.core_name != info.name {
                    return Err("This state was saved with a different emulator core.".into());
                }
                if header.core_version != info.version {
                    return Err("This state was saved with a different core version.".into());
                }
                if header.content_tag.as_deref() != Some(content.as_str()) {
                    return Err("This state was saved with a different ROM or patch.".into());
                }

                state
            }
        };
        let before_load = core.serialize().map_err(|error| error.to_string())?;
        core.take_core_messages(); // of earlier frames; the host has logged them
        if let Err(error) = core.unserialize(&state) {
            let reason = core.take_core_messages().pop();
            core.unserialize(&before_load)
                .map_err(|_| "The core could not restore the current game.")?;
            if matches!(self, Self::Shared { .. }) {
                if let Some(reason) = reason {
                    return Err(reason);
                }
                return Err(format!("The core could not load this state. It may come from a newer {} version: update Nostyra.",core.core_info().name));
            }
            return Err(error.to_string());
        }
        Ok(())
    }
}
