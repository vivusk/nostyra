//! What the run-ahead and rewind checks may expect from a core.

/// What a core guarantees under run-ahead (mGBA: same relaxations, see
/// `handheld_real_core_suite_tests`). Mesen (M6 phase-00 spike): its serialized
/// state keeps one byte that differs after an unserialize, and it drops its pending
/// audio (about half a frame) once on the first unserialize — gameplay, SRAM and the
/// presented frames are still exact, so only those two checks relax.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunAheadExpectations {
    pub exact_state: bool,
    pub exact_audio: bool,
    /// A state the core was restored from serializes back to the same bytes (rewind
    /// check). False for mGBA in GBA mode: it recomputes 4 bytes on its first load.
    pub exact_round_trip: bool,
    /// Bytes two serializes of the same moment may differ in (rewind checks compare
    /// with this tolerance, and so does `exact_state`). 0 for every core but PCSX
    /// ReARMed, whose serialize bumps a counter inside the state on each call (M8
    /// phase 05), and our GBA core, whose load moves times nothing reads.
    pub state_jitter_bytes: usize,
    /// Bytes at the end of a state that hold a cartridge clock which follows the computer's:
    /// runs made one after the other differ there. Not compared; all before them is.
    pub clock_at_end: usize,
    /// The first frame after an unserialize shows stale rows (the partly drawn frame is
    /// not in the state: Stella, Handy; M17 spike); every later frame is exact. The
    /// presented-frame check skips that one frame.
    pub stale_first_frame: bool,
}

impl RunAheadExpectations {
    /// Equal up to `state_jitter_bytes` differing bytes, without the clock at the end.
    pub(crate) fn same_state(&self, a: &[u8], b: &[u8]) -> bool {
        let compared = a.len().saturating_sub(self.clock_at_end);
        let pairs = a.iter().zip(b).take(compared);
        a.len() == b.len() && pairs.filter(|(x, y)| x != y).count() <= self.state_jitter_bytes
    }
}

/// Every check strict (snes9x).
pub(crate) const EXACT_RUN_AHEAD: RunAheadExpectations = RunAheadExpectations {
    exact_state: true,
    exact_audio: true,
    exact_round_trip: true,
    state_jitter_bytes: 0,
    clock_at_end: 0,
    stale_first_frame: false,
};
