//! Counters and clocks for measuring. Nothing in the machine depends on them.

/// What takes the computer's time.
#[derive(Clone, Copy, Debug)]
pub enum Unit {
    /// Going through lists of commands, with copies of vertices and textures.
    Lists,
    /// Waiting for a picture that is to be shown, and drawing in the meantime.
    Show,
}

pub const UNITS: usize = 2;

#[derive(Default)]
pub struct Profile {
    /// Tells the time in milliseconds. Not every computer has the same.
    pub clock: Option<fn() -> f64>,
    pub time: [f64; UNITS],
    /// Half cycles in which the processor had work, and in which it had none.
    pub busy: u64,
    pub idle: u64,
    pub calls: u64,
    pub instructions: u64,
    #[cfg(feature = "profile")]
    pub kinds: Vec<u64>,
    /// How often one kind follows another.
    #[cfg(feature = "profile")]
    pub pairs: Vec<u64>,
    #[cfg(feature = "profile")]
    pub last: usize,
}

impl Profile {
    #[inline(always)]
    pub fn count(&mut self, _kind: u16) {
        #[cfg(feature = "profile")]
        // Pairs count what they are made of.
        if usize::from(_kind) < crate::op::NAMES.len() && _kind != 0 {
            self.instructions += 1;
            self.kinds.resize(256, 0);
            self.pairs.resize(256 * 256, 0);
            self.kinds[usize::from(_kind)] += 1;
            self.pairs[self.last * 256 + usize::from(_kind)] += 1;
            self.last = _kind.into();
        }
    }

    pub fn start(&self) -> f64 {
        self.clock.map_or(0.0, |clock| clock())
    }

    pub fn stop(&mut self, unit: Unit, start: f64) {
        if let Some(clock) = self.clock {
            self.time[unit as usize] += clock() - start;
        }
    }
}
