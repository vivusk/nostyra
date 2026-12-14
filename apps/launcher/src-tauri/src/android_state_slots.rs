//! Local Android save-state slots. Metadata and core bytes commit as one file.

use ipc_protocol::{state_slot_file, StateSidecar, STATE_FILE_EXT};
use libretro_host::CoreSession;
use md5::{Digest, Md5};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

const SLOT_COUNT: u8 = 5;
const MAGIC: &[u8] = b"NSTYA\x01";
const MAX_STATE: usize = 32 * 1024 * 1024;
const MAX_HEADER: usize = 64 * 1024;

pub struct StateSlots {
    directory: PathBuf,
    content: String,
}

impl StateSlots {
    pub fn new(directory: PathBuf, rom: &Path) -> io::Result<Self> {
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
        Ok(Self {
            directory,
            content: hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }

    fn path(&self, slot: i32) -> Result<PathBuf, String> {
        let slot = u8::try_from(slot)
            .ok()
            .filter(|slot| (1..=SLOT_COUNT).contains(slot))
            .ok_or("Choose a slot from 1 to 5.")?;
        Ok(state_slot_file(&self.directory, slot, STATE_FILE_EXT))
    }

    pub fn occupied(&self) -> i32 {
        (1..=SLOT_COUNT)
            .filter(|slot| state_slot_file(&self.directory, *slot, STATE_FILE_EXT).is_file())
            .fold(0, |mask, slot| mask | (1 << (slot - 1)))
    }

    pub fn save(&self, slot: i32, core: &mut CoreSession) -> Result<(), String> {
        let path = self.path(slot)?;
        let bytes = core.serialize().map_err(|error| error.to_string())?;
        if bytes.is_empty() || bytes.len() > MAX_STATE {
            return Err("Save state is empty or too large.".into());
        }
        let info = core.core_info();
        let sidecar = StateSidecar {
            core_name: info.name.clone(),
            core_version: info.version.clone(),
            content_tag: Some(self.content.clone()),
            state_len: Some(bytes.len() as u64),
            state_crc32: Some(crc32fast::hash(&bytes)),
            build: Some("android".into()),
            ..StateSidecar::default()
        };
        let header = serde_json::to_vec(&sidecar).map_err(|error| error.to_string())?;
        let header_size = u32::try_from(header.len()).map_err(|error| error.to_string())?;
        let mut file = Vec::with_capacity(MAGIC.len() + 4 + header.len() + bytes.len());
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&header_size.to_le_bytes());
        file.extend_from_slice(&header);
        file.extend_from_slice(&bytes);
        fs::create_dir_all(&self.directory).map_err(|error| error.to_string())?;
        config_layers::write_atomically(&path, &file)
            .map_err(|_| "Could not write the state file.".into())
    }

    pub fn load(&self, slot: i32, core: &mut CoreSession) -> Result<(), String> {
        let path = self.path(slot)?;
        let file = File::open(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => format!("Slot {slot} is empty."),
            _ => "Could not open the state file.".into(),
        })?;
        let mut bytes = Vec::new();
        file.take((MAX_HEADER + MAX_STATE + MAGIC.len() + 5) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read the state file.")?;
        let (header, state) = decode(&bytes).ok_or("This save state is damaged.")?;
        let info = core.core_info();
        if header.core_name != info.name {
            return Err("This state was saved with a different emulator core.".into());
        }
        if header.core_version != info.version {
            return Err("This state was saved with a different core version.".into());
        }
        if header.content_tag.as_deref() != Some(self.content.as_str()) {
            return Err("This state was saved with a different ROM or patch.".into());
        }
        let before_load = core.serialize().map_err(|error| error.to_string())?;
        if let Err(error) = core.unserialize(state) {
            core.unserialize(&before_load)
                .map_err(|_| "The core could not restore the current game.")?;
            return Err(error.to_string());
        }
        Ok(())
    }
}

fn decode(file: &[u8]) -> Option<(StateSidecar, &[u8])> {
    let file = file.strip_prefix(MAGIC)?;
    let (size, payload) = file.split_first_chunk::<4>()?;
    let size = u32::from_le_bytes(*size) as usize;
    if size > MAX_HEADER {
        return None;
    }
    let (header, state) = payload.split_at_checked(size)?;
    let header: StateSidecar = serde_json::from_slice(header).ok()?;
    (!state.is_empty()
        && state.len() <= MAX_STATE
        && header.state_len == Some(state.len() as u64)
        && header.state_crc32 == Some(crc32fast::hash(state)))
    .then_some((header, state))
}
