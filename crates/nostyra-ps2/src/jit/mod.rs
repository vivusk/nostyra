//! Translated code. Nothing here yet but its place: everything is interpreted.

use crate::console::Console;

#[derive(Default)]
pub struct Jit {}

impl Jit {
    pub fn programs_changed(&mut self, _: usize) {}
    pub fn memory_changed(&mut self, _: u32, _: u32) {}
}

impl Console {
    /// The program says that it wrote code.
    pub fn code_changed(&mut self) {}

    pub fn run_translated(&mut self) {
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
