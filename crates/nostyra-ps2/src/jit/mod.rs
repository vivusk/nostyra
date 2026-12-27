//! Translated code: blocks of the main processor's instructions and programs of the vector
//! units, rewritten for the machine that runs the core. Whatever it does, it does bit for
//! bit as the interpreter does it.

#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
#[cfg_attr(target_arch = "wasm32", path = "wasm/blocks.rs")]
mod blocks;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
mod calls;
#[cfg(target_arch = "aarch64")]
#[path = "arm64/mod.rs"]
mod machine;
#[cfg(target_arch = "x86_64")]
#[path = "x64/mod.rs"]
mod machine;
#[cfg(target_arch = "wasm32")]
#[path = "wasm/mod.rs"]
mod machine;
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod memory;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
mod plan;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
mod translate;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
#[cfg_attr(target_arch = "wasm32", path = "wasm/unit_code.rs")]
mod unit_code;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
mod units;

#[cfg(test)]
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
mod tests;

use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::vu::Vu;

/// Bytes of main memory that are looked at together when something was written there.
const PAGE: u32 = 4096;

/// Why translated code came back: the next block is one for the interpreter.
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "x86_64",
    target_arch = "wasm32"
))]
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

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    fn is_empty(&self) -> bool {
        !self.any
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    fn watch(&mut self, page: u32) {
        if let Some(page) = self.pages.get_mut(page as usize) {
            *page = Page::Code;
        }
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    fn take(&mut self) -> Vec<u32> {
        self.any = false;
        let all: Vec<u32> = (0..self.pages.len() as u32)
            .filter(|page| self.pages[*page as usize] == Page::Suspect)
            .collect();
        for &page in &all {
            self.pages[page as usize] = Page::Code;
        }
        all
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
    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    blocks: Option<Box<blocks::Blocks>>,
    /// The vector units' programs have memory of their own: they run while a block of the
    /// main processor waits for them.
    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    units: Option<Box<units::Units>>,
    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    refused: bool,
}

impl Default for Jit {
    fn default() -> Self {
        Self {
            suspects: Suspects::new(),
            #[cfg(any(
                target_arch = "aarch64",
                target_arch = "x86_64",
                target_arch = "wasm32"
            ))]
            blocks: None,
            #[cfg(any(
                target_arch = "aarch64",
                target_arch = "x86_64",
                target_arch = "wasm32"
            ))]
            units: None,
            #[cfg(any(
                target_arch = "aarch64",
                target_arch = "x86_64",
                target_arch = "wasm32"
            ))]
            refused: false,
        }
    }
}

impl Jit {
    /// The program memory of a vector unit has another content, or its flags are wanted.
    pub fn programs_changed(&mut self, unit: usize) {
        #[cfg(any(
            target_arch = "aarch64",
            target_arch = "x86_64",
            target_arch = "wasm32"
        ))]
        if let Some(units) = &mut self.units {
            units.contents[unit] = None;
        }
        #[cfg(not(any(
            target_arch = "aarch64",
            target_arch = "x86_64",
            target_arch = "wasm32"
        )))]
        let _ = unit;
    }

    pub fn memory_changed(&mut self, at: u32, bytes: u32) {
        let first = at as usize & (RAM_BYTES - 1);
        let last = first + bytes.max(1) as usize - 1;
        self.suspects
            .suspect(first / PAGE as usize, last / PAGE as usize);
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    pub fn work(&self) -> Work {
        self.blocks.as_ref().map_or(Work::default(), |b| b.work)
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    pub fn unit_work(&self) -> Work {
        self.units.as_ref().map_or(Work::default(), |u| u.work)
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    fn take_units(&mut self) -> Option<Box<units::Units>> {
        if self.units.is_none() && !self.refused {
            self.units = units::Units::new().map(Box::new);
            self.refused = self.units.is_none();
        }
        self.units.take()
    }

    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    fn take(&mut self) -> Option<Box<blocks::Blocks>> {
        if self.blocks.is_none() && !self.refused {
            self.blocks = blocks::Blocks::new().map(Box::new);
            self.refused = self.blocks.is_none();
        }
        self.blocks.take()
    }
}

impl Console {
    /// The program says that it wrote code.
    pub fn code_changed(&mut self) {
        self.jit.memory_changed(0, RAM_BYTES as u32);
    }

    pub fn run_translated(&mut self) {
        #[cfg(any(
            target_arch = "aarch64",
            target_arch = "x86_64",
            target_arch = "wasm32"
        ))]
        if let Some(mut blocks) = self.jit.take() {
            blocks.run(self);
            self.jit.blocks = Some(blocks);
            return;
        }
        self.interpret_slice();
    }

    /// Runs a program of a vector unit; gives the cycles it took.
    pub fn run_unit_translated(&mut self, unit: usize, pc: u32) -> u32 {
        #[cfg(any(
            target_arch = "aarch64",
            target_arch = "x86_64",
            target_arch = "wasm32"
        ))]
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
        #[cfg(any(
            target_arch = "aarch64",
            target_arch = "x86_64",
            target_arch = "wasm32"
        ))]
        if let Some(running) = &mut units {
            let cycles = running.run(unit, vu, pc, &mut kick);
            self.jit.units = units;
            return cycles;
        }
        vu.run(pc, &mut |vu, (at, _)| kick(vu, at))
    }
}
