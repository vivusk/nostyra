//! Translated code: blocks of the main processor's instructions and programs of the vector
//! units, rewritten for the machine that runs the core. Whatever it does, it does bit for
//! bit as the interpreter does it.

#[cfg(target_arch = "aarch64")]
#[path = "arm64/mod.rs"]
mod machine;
#[cfg(target_arch = "x86_64")]
#[path = "x64/mod.rs"]
mod machine;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod memory;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod native;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod plan;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod translate;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod units;

#[cfg(test)]
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod tests;

use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::vu::Vu;

/// Bytes of main memory that are looked at together when something was written there.
const PAGE: u32 = 4096;

/// Why translated code came back: the next block is one for the interpreter.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
const INTERPRET: u64 = 1;

#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub blocks: u64,
    pub instructions: u64,
    /// Units of machine code.
    pub written: u64,
    pub dropped: u64,
    pub cleared: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Data,
    /// Blocks were made from it.
    Code,
    /// And it may have been written since.
    Suspect,
}

/// Pages from which code was translated, and whether that may have changed.
struct Suspects {
    pages: Vec<Page>,
    any: bool,
}

impl Suspects {
    fn new() -> Self {
        Self {
            pages: vec![Page::Data; RAM_BYTES / PAGE as usize],
            any: false,
        }
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    fn is_empty(&self) -> bool {
        !self.any
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    fn watch(&mut self, page: u32) {
        if let Some(page) = self.pages.get_mut(page as usize) {
            *page = Page::Code;
        }
    }

    fn suspect(&mut self, first: usize, last: usize) {
        let end = (last + 1).min(self.pages.len());
        for page in &mut self.pages[first.min(end)..end] {
            if *page == Page::Code {
                *page = Page::Suspect;
                self.any = true;
            }
        }
    }
}

pub struct Jit {
    suspects: Suspects,
    /// Away while it runs.
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    native: Option<Box<native::Native>>,
    /// The vector units' programs have memory of their own: they run while a block of the
    /// main processor waits for them.
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    units: Option<Box<units::Units>>,
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    refused: bool,
}

impl Default for Jit {
    fn default() -> Self {
        Self {
            suspects: Suspects::new(),
            #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
            native: None,
            #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
            units: None,
            #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
            refused: false,
        }
    }
}

impl Jit {
    /// The program memory of a vector unit has another content, or its flags are wanted.
    pub fn programs_changed(&mut self, unit: usize) {
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        if let Some(units) = &mut self.units {
            units.contents[unit] = None;
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        let _ = unit;
    }

    pub fn memory_changed(&mut self, at: u32, bytes: u32) {
        let first = at as usize & (RAM_BYTES - 1);
        let last = first + bytes.max(1) as usize - 1;
        self.suspects
            .suspect(first / PAGE as usize, last / PAGE as usize);
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    pub fn work(&self) -> Work {
        self.native.as_ref().map_or(Work::default(), |n| n.work)
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    pub fn unit_work(&self) -> Work {
        self.units.as_ref().map_or(Work::default(), |u| u.work)
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    fn take_units(&mut self) -> Option<Box<units::Units>> {
        if self.units.is_none() && !self.refused {
            self.units = units::Units::new().map(Box::new);
            self.refused = self.units.is_none();
        }
        self.units.take()
    }

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    fn take(&mut self) -> Option<Box<native::Native>> {
        if self.native.is_none() && !self.refused {
            self.native = native::Native::new().map(Box::new);
            self.refused = self.native.is_none();
        }
        self.native.take()
    }
}

impl Console {
    /// The program says that it wrote code.
    pub fn code_changed(&mut self) {
        self.jit.memory_changed(0, RAM_BYTES as u32);
    }

    pub fn run_translated(&mut self) {
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        if let Some(mut native) = self.jit.take() {
            native.run(self);
            self.jit.native = Some(native);
            return;
        }
        self.interpret_slice();
    }

    /// Runs a program of a vector unit; gives the cycles it took.
    pub fn run_unit_translated(&mut self, unit: usize, pc: u32) -> u32 {
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        let mut units = self.jit.take_units();
        let vu = if unit == 0 {
            &mut self.vu0
        } else {
            &mut self.vu1
        };
        let (gs, path) = (&mut self.gs, &mut self.first_path);
        // Only the second unit has a way to the graphics chip.
        let mut kick = |vu: &mut Vu, at: u32| {
            if unit == 1 {
                crate::console::send(gs, path, &vu.data, at);
            }
        };
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        if let Some(running) = &mut units {
            let cycles = running.run(unit, vu, pc, &mut kick);
            self.jit.units = units;
            return cycles;
        }
        vu.run(pc, &mut |vu, (at, _)| kick(vu, at))
    }
}
