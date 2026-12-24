//! The files of one save-state slot, serialized and ready to write (also off the frame
//! thread: `state_thumbnail_writer`).

use std::path::PathBuf;

use config_layers::write_atomically;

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
        write_atomically(&self.state.0, &self.state.1)?;
        Ok(())
    }

    /// State size in bytes (logs).
    pub fn state_len(&self) -> usize {
        self.state.1.len()
    }

    /// From (path, bytes) of the sidecar and of the state.
    pub fn from_parts(sidecar: (PathBuf, Vec<u8>), state: (PathBuf, Vec<u8>)) -> Self {
        Self { sidecar, state }
    }
}
