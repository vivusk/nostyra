//! Tengen RAMBO-1: like the MMC3, with more banks and a counter that can also count cycles.

use nostyra_core_kit::state_fields;

use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

/// CPU cycles to a step of the counter.
const PRESCALER: u8 = 4;

pub struct Rambo1 {
    select: u8,
    banks: [u8; 16],
    horizontal: bool,
    latch: u8,
    counter: u8,
    reload: bool,
    every_cycle: bool,
    prescaler: u8,
    on: bool,
    irq: bool,
    /// Mapper 158: the highest line of the CHR banks selects the nametables.
    wired_tables: bool,
}

state_fields!(Rambo1: select, banks, horizontal, latch, counter, reload, every_cycle, prescaler,
    on, irq);

impl Rambo1 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            select: 0,
            banks: [0, 2, 4, 5, 6, 7, 0, 1, 1, 3, 0, 0, 0, 0, 0, 2],
            horizontal: false,
            latch: 0,
            counter: 0,
            reload: false,
            every_cycle: false,
            prescaler: 0,
            on: false,
            irq: false,
            wired_tables: cart.mapper == 158,
        }
    }

    fn step(&mut self) {
        if self.reload {
            // One more than on the MMC3 after a program asked for it.
            self.counter = self.latch | u8::from(self.latch != 0);
            self.reload = false;
        } else if self.counter == 0 {
            self.counter = self.latch;
        } else {
            self.counter -= 1;
        }
        self.irq |= self.counter == 0 && self.on;
    }
}

impl Board for Rambo1 {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        match address & 0xE001 {
            0x8000 => self.select = value,
            0x8001 => self.banks[usize::from(self.select & 0xF)] = value,
            0xA000 => self.horizontal = value & 1 != 0,
            0xC000 => self.latch = value,
            0xC001 => {
                self.every_cycle = value & 1 != 0;
                self.reload = true;
                self.prescaler = 0;
            }
            0xE000 => (self.on, self.irq) = (false, false),
            0xE001 => self.on = true,
            _ => {}
        }
    }

    fn banks(&self, banks: &mut Banks) {
        let bank = |number: usize| u32::from(self.banks[number]);
        let swap = if self.select & 0x80 != 0 { 4 } else { 0 };
        let chr = if self.select & 0x20 != 0 {
            [bank(0), bank(8), bank(1), bank(9)]
        } else {
            [bank(0) & !1, bank(0) | 1, bank(1) & !1, bank(1) | 1]
        };
        let chr = [
            chr[0],
            chr[1],
            chr[2],
            chr[3],
            bank(2),
            bank(3),
            bank(4),
            bank(5),
        ];
        let lines = if self.wired_tables { 0x7F } else { 0xFF };
        for (slot, bank) in chr.into_iter().enumerate() {
            banks.chr1(slot ^ swap, bank & lines);
        }
        let order = if self.select & 0x40 != 0 {
            [0xF, 6, 7]
        } else {
            [6, 7, 0xF]
        };
        for (slot, number) in order.into_iter().enumerate() {
            banks.prg8(slot, bank(number) as i32);
        }
        banks.prg8(3, -1);
        if self.wired_tables {
            for table in 0..4 {
                banks.nametables[table] = chr[table ^ swap] >> 7 & 1;
            }
        } else {
            banks.mirror_horizontally(self.horizontal);
        }
    }

    fn repair(&mut self) {
        self.prescaler %= PRESCALER;
    }

    fn timer(&self) -> Timer {
        if self.every_cycle {
            Timer::Cycles
        } else {
            Timer::Rises
        }
    }

    fn count(&mut self, steps: u32) {
        if !self.every_cycle {
            (0..steps).for_each(|_| self.step());
            return;
        }
        let cycles = steps + u32::from(self.prescaler);
        self.prescaler = (cycles % u32::from(PRESCALER)) as u8;
        (0..cycles / u32::from(PRESCALER)).for_each(|_| self.step());
    }

    fn steps_to_irq(&self) -> Option<u32> {
        if !self.on || self.irq {
            return None;
        }
        let latch = u32::from(self.latch);
        let steps = match () {
            () if self.reload => (latch | u32::from(latch != 0)) + 1,
            () if self.counter == 0 => latch + 1,
            () => self.counter.into(),
        };
        Some(if self.every_cycle {
            steps * u32::from(PRESCALER) - u32::from(self.prescaler)
        } else {
            steps
        })
    }

    fn irq(&self) -> bool {
        self.irq
    }

    fn irq_delay(&self) -> i32 {
        2
    }
}
