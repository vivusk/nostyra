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
    /// Exact as well, but so large that taking one for every other frame leaves too little time
    /// for the game: run-ahead and rewind are refused.
    TooLarge,
}

/// Where one memory card slot of a core lives in the game's save folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryCardSlot {
    /// The libretro `SAVE_RAM` buffer (persisted by the runner as the save file).
    SaveRam,
    /// A file the core reads and writes itself in the save directory.
    CoreFile(&'static str),
}

/// Files that hold a second copy of a core's battery RAM (see
/// [`CoreSpec::save_ram_mirror`](crate::CoreSpec::save_ram_mirror)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveRamMirror {
    /// Battery RAM of exactly one of `sizes` bytes is also kept in
    /// `<content>.<prefix><size>` (`Game.eeprom256`), where the other core of the
    /// system reads and writes it by itself. Only for cartridges with one of `mappers`
    /// in their iNES header ([`ines_mapper`](crate::ines_mapper)): battery RAM of these
    /// sizes on other boards is in `save.srm` for every core.
    SizedSuffix {
        sizes: &'static [usize],
        prefix: &'static str,
        mappers: &'static [u16],
    },
}
