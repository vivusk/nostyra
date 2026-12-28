//! The files of one save-state slot, serialized and ready to write (also off the frame
//! thread: `state_thumbnail_writer`).

use std::path::PathBuf;

use config_layers::write_atomically;
use ipc_protocol::pack_state;

/// A serialized slot ready to write: sidecar and state file (path, bytes).
pub struct StateFiles {
    sidecar: (PathBuf, Vec<u8>),
    state: (PathBuf, Vec<u8>),
}

impl StateFiles {
    /// Sidecar first: a crash in between never leaves a state without metadata;
    /// old state + new sidecar then fails the length / CRC check ("damaged"),
    /// refused before the core.
    pub fn write(&self) -> anyhow::Result<()> {
        write_atomically(&self.sidecar.0, &self.sidecar.1)?;
        write_atomically(&self.state.0, &pack_state(&self.state.1))?;
        Ok(())
    }

    /// Size of the core's bytes (logs); the file is smaller.
    pub fn state_len(&self) -> usize {
        self.state.1.len()
    }

    /// From (path, bytes) of the sidecar and of the state, as the core gave it.
    pub fn from_parts(sidecar: (PathBuf, Vec<u8>), state: (PathBuf, Vec<u8>)) -> Self {
        Self { sidecar, state }
    }
}
