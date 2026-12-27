//! Which register of this machine holds which of the console's while a block runs.

/// A register of this machine, by its number.
pub type Reg = u32;

#[derive(Clone)]
pub struct Regs {
    pool: &'static [Reg],
    /// The place in the pool of each of the 32 registers.
    place: [Option<u8>; 32],
    /// The register in each place, and when it was last used.
    held: [Option<u8>; 32],
    used: [u32; 32],
    dirty: u32,
    clock: u32,
    /// Places that this instruction uses, which must stay.
    pinned: u32,
}

/// What the translator has to do for a register.
pub struct Given {
    pub reg: Reg,
    /// A register to write back first.
    pub store: Option<(usize, Reg)>,
    pub load: bool,
}

impl Regs {
    pub fn new(pool: &'static [Reg]) -> Self {
        Self {
            pool,
            place: [None; 32],
            held: [None; 32],
            used: [0; 32],
            dirty: 0,
            clock: 0,
            pinned: 0,
        }
    }

    /// Gives register `number` a place; `write` marks it changed, `load` says whether its
    /// old value is needed.
    pub fn take(&mut self, number: usize, load: bool, write: bool) -> Given {
        self.clock += 1;
        if write {
            self.dirty |= 1 << number;
        }
        if let Some(place) = self.place[number] {
            let place = place as usize;
            self.used[place] = self.clock;
            self.pinned |= 1 << place;
            return Given {
                reg: self.pool[place],
                store: None,
                load: false,
            };
        }
        let free = (0..self.pool.len())
            .filter(|&p| self.pinned >> p & 1 == 0)
            .min_by_key(|&p| (self.held[p].is_some(), self.used[p]))
            .unwrap_or(0);
        let mut store = None;
        if let Some(old) = self.held[free] {
            let old = old as usize;
            self.place[old] = None;
            if self.dirty >> old & 1 != 0 {
                self.dirty &= !(1 << old);
                store = Some((old, self.pool[free]));
            }
        }
        self.held[free] = Some(number as u8);
        self.place[number] = Some(free as u8);
        self.used[free] = self.clock;
        self.pinned |= 1 << free;
        Given {
            reg: self.pool[free],
            store,
            load,
        }
    }

    /// The instruction is over.
    pub fn unpin(&mut self) {
        self.pinned = 0;
    }

    /// Registers that memory does not have yet.
    pub fn changed(&self) -> Vec<(usize, Reg)> {
        self.all()
            .into_iter()
            .filter(|(number, _)| self.dirty >> number & 1 != 0)
            .collect()
    }

    pub fn all(&self) -> Vec<(usize, Reg)> {
        self.held
            .iter()
            .zip(self.pool)
            .filter_map(|(held, &reg)| held.map(|number| (number as usize, reg)))
            .collect()
    }

    pub fn forget(&mut self) {
        *self = Self::new(self.pool);
    }
}
