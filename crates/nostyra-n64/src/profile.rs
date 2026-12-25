//! Host time per unit, for measurements only. Without the feature `profile` all of this is
//! empty.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    Cpu,
    Rsp,
    Rdp,
    Video,
}
pub const UNITS: usize = 4;

#[derive(Default)]
pub struct Profile {
    /// Seconds per unit, each without the others that it called.
    pub seconds: [f64; UNITS],
    #[cfg(feature = "profile")]
    open: Vec<(Unit, f64)>,
    /// A clock in seconds. WebAssembly has none of its own.
    pub clock: Option<fn() -> f64>,
    pub instructions: u64,
    pub rsp_instructions: u64,
    pub pixels: u64,
    pub shapes: u64,
    /// Cycles of the CPU that it waited for an interrupt, and that the RDP worked.
    pub idle: u64,
    pub rdp_cycles: u64,
}

#[cfg(feature = "profile")]
impl Profile {
    pub fn enter(&mut self, unit: Unit) {
        let Some(clock) = self.clock else { return };
        let now = clock();
        if let Some((outer, since)) = self.open.last_mut() {
            self.seconds[*outer as usize] += now - *since;
            *since = now;
        }
        self.open.push((unit, now));
    }

    pub fn leave(&mut self) {
        let Some(clock) = self.clock else { return };
        let now = clock();
        if let Some((unit, since)) = self.open.pop() {
            self.seconds[unit as usize] += now - since;
        }
        if let Some((_, since)) = self.open.last_mut() {
            *since = now;
        }
    }

    pub fn count(&mut self, instructions: u64) {
        self.instructions += instructions;
    }

    pub fn count_rsp(&mut self, instructions: u64) {
        self.rsp_instructions += instructions;
    }

    pub fn count_drawn(&mut self, (pixels, shapes): (u64, u64)) {
        self.pixels += pixels;
        self.shapes += shapes;
    }

    pub fn count_idle(&mut self, cycles: u64) {
        self.idle += cycles;
    }

    pub fn count_rdp_cycles(&mut self, cycles: u64) {
        self.rdp_cycles += cycles;
    }
}

#[cfg(not(feature = "profile"))]
impl Profile {
    #[inline(always)]
    pub fn enter(&mut self, _unit: Unit) {}
    #[inline(always)]
    pub fn leave(&mut self) {}
    #[inline(always)]
    pub fn count(&mut self, _instructions: u64) {}
    #[inline(always)]
    pub fn count_rsp(&mut self, _instructions: u64) {}
    #[inline(always)]
    pub fn count_drawn(&mut self, _drawn: (u64, u64)) {}
    #[inline(always)]
    pub fn count_idle(&mut self, _cycles: u64) {}
    #[inline(always)]
    pub fn count_rdp_cycles(&mut self, _cycles: u64) {}
}
