//! Small value types of [`crate::CoreSpec`]: where the core comes from, how exact its
//! save states are and where its memory cards live.

/// Where a core's library comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreSource {
    /// Downloaded from the libretro buildbot.
    Buildbot,
    /// Written by us: built and shipped with the app, never downloaded.
    Bundled,
}

/// Save-state quality of a core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveStateQuality {
    /// A state captures the exact frame: run-ahead and rewind may use it.
    Deterministic,
    /// Slots and resume work, but serializing advances the emulation to a safe point
    /// (and may poll input), so run-ahead and rewind are refused.
    Serialized,
}

/// Where one memory card slot of a core lives in the game's save folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryCardSlot {
    /// The libretro `SAVE_RAM` buffer (persisted by the runner as the save file).
    SaveRam,
    /// A file the core reads and writes itself in the save directory.
    CoreFile(&'static str),
}
