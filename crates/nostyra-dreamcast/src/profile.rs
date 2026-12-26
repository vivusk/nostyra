//! Counters and clocks for measuring. Nothing in the machine depends on them.

/// What takes the computer's time.
#[derive(Clone, Copy, Debug)]
pub enum Unit {
    /// Sorting triangles into tiles.
    Tiles,
    /// Getting a picture ready for the drawing threads.
    Prepare,
    /// Drawing on the machine's own thread, or waiting for the others.
    Draw,
    /// From video memory to the screen.
    Show,
    /// The effects of the sound chip.
    Effects,
}

pub const UNITS: usize = 5;

#[derive(Default)]
pub struct Profile {
    /// Tells the time in milliseconds. Not every computer has the same.
    pub clock: Option<fn() -> f64>,
    pub time: [f64; UNITS],
    pub instructions: u64,
    /// Time of the machine that a program spent waiting for something, in half cycles.
    pub waiting: u64,
    pub triangles: u64,
    pub pictures: u64,
    #[cfg(feature = "profile")]
    pub kinds: Vec<u64>,
}

impl Profile {
    #[inline(always)]
    pub fn count(&mut self, _kind: u8) {
        #[cfg(feature = "profile")]
        // Pairs count what they are made of.
        if usize::from(_kind) < crate::op::NAMES.len() {
            self.instructions += 1;
            self.kinds.resize(256, 0);
            self.kinds[usize::from(_kind)] += 1;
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
