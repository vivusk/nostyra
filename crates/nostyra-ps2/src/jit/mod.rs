//! Translated code: blocks of the main processor's instructions and programs of the vector
//! units, rewritten for the machine that runs the core. Whatever it does, it does bit for
//! bit as the interpreter does it.

#[cfg(target_arch = "aarch64")]
#[path = "arm64/mod.rs"]
mod machine;
#[cfg(target_arch = "aarch64")]
mod memory;
#[cfg(target_arch = "aarch64")]
mod native;
#[cfg(target_arch = "aarch64")]
mod units;

#[cfg(test)]
#[cfg(target_arch = "aarch64")]
mod tests;

use crate::bus::RAM_BYTES;
use crate::console::Console;

/// Bytes of main memory that are looked at together when something was written there.
const PAGE: u32 = 4096;

/// Why translated code came back: the next block is one for the interpreter.
#[cfg(target_arch = "aarch64")]
const INTERPRET: u64 = 1;

/// Words that a vector unit's program has for its pipelines.
#[cfg(target_arch = "aarch64")]
const UNIT_STATE: usize = 64;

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

    #[cfg(target_arch = "aarch64")]
    fn is_empty(&self) -> bool {
        !self.any
    }

    #[cfg(target_arch = "aarch64")]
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
    #[cfg(target_arch = "aarch64")]
    native: Option<Box<native::Native>>,
    #[cfg(target_arch = "aarch64")]
    refused: bool,
}

impl Default for Jit {
    fn default() -> Self {
        Self {
            suspects: Suspects::new(),
            #[cfg(target_arch = "aarch64")]
            native: None,
            #[cfg(target_arch = "aarch64")]
            refused: false,
        }
    }
}

impl Jit {
    pub fn programs_changed(&mut self, _: usize) {}

    pub fn memory_changed(&mut self, at: u32, bytes: u32) {
        let first = at as usize & (RAM_BYTES - 1);
        let last = first + bytes.max(1) as usize - 1;
        self.suspects
            .suspect(first / PAGE as usize, last / PAGE as usize);
    }

    #[cfg(target_arch = "aarch64")]
    pub fn work(&self) -> Work {
        self.native.as_ref().map_or(Work::default(), |n| n.work)
    }

    #[cfg(target_arch = "aarch64")]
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
        #[cfg(target_arch = "aarch64")]
        if let Some(mut native) = self.jit.take() {
            native.run(self);
            self.jit.native = Some(native);
            return;
        }
        while self.cpu.slice > 0 {
            self.interpret_block();
        }
    }

    pub fn run_unit_translated(&mut self, unit: usize, pc: u32) -> u32 {
        if unit == 0 {
            return self.vu0.run(pc, &mut |_, _| {});
        }
        let (gs, path) = (&mut self.gs, &mut self.first_path);
        self.vu1.run(pc, &mut |vu, (at, _)| {
            crate::console::send(gs, path, &vu.data, at);
        })
    }
}
