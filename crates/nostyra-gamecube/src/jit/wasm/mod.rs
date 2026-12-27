//! Translated code for browsers. A page cannot run code from memory, but it can add
//! modules, and that takes a while: the interpreter runs everything first, and what comes
//! often is translated together with the code around it.

mod access;
pub mod asm;
pub mod bridge;
mod conditions;
mod floating;
mod integer;
pub mod sites;
mod translate;

use super::{entries, entry, line, Work};
use crate::blocks::ends_block;
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::interp::Op;
use crate::model::Model;
use bridge::Code;
use translate::Places;

const WAITS: u32 = super::WAITS as u32;
const STALE: u32 = super::STALE as u32;
/// Translated code cannot run this block now: the interpreter does.
const REFUSED: u32 = 3;

/// How often the interpreter runs a block before it is translated.
const PATIENCE: u8 = 40;
/// The most blocks in a module.
const LARGEST_MODULE: usize = 128;
/// Functions that the table may have before everything starts anew.
const ROOM: u32 = 1 << 16;

/// Blocks that were translated together. They go together, too: they call each other
/// directly.
struct Module {
    /// Addresses and lengths in bytes.
    blocks: Vec<(u32, u32)>,
    /// The first one's function.
    base: u32,
}

pub struct Jit {
    code: Code,
    /// The function of each address's block; 0 leads out.
    table: Vec<u32>,
    /// How often the interpreter ran the block at each address.
    heat: Vec<u8>,
    modules: Vec<Module>,
    /// Lines of 32 bytes that blocks come from.
    lines: Vec<bool>,
    /// The next function's number.
    free: u32,
    /// Where the console's memory and its locked cache are.
    memories: [usize; 2],
    /// See `PATIENCE`.
    pub patience: u8,
    pub work: Work,
}

impl Jit {
    pub fn new() -> Option<Self> {
        Self::of(Model::GameCube)
    }

    pub fn of(model: Model) -> Option<Self> {
        let mut nothing = asm::Asm::default();
        translate::leave(&mut nothing, 0);
        Some(Self {
            code: Code::new(&asm::stubs(nothing))?,
            table: vec![0; entries(model)],
            heat: vec![0; entries(model)],
            modules: Vec::new(),
            lines: vec![false; model.memory_bytes() / 32],
            free: 1,
            memories: [0; 2],
            patience: PATIENCE,
            work: Work::default(),
        })
    }

    /// Runs the console's slice.
    pub(crate) fn run(mut self: Box<Self>, console: &mut Console) -> Box<Self> {
        console.dsp.translate();
        let memories = [&console.ram, &console.cache].map(|memory| memory.as_ptr() as usize);
        if memories != self.memories {
            self.clear();
            self.memories = memories;
        }
        while console.cpu.slice > 0 {
            self.forget_changed(console);
            let pc = console.cpu.pc;
            let mut function = self.table[entry(pc, self.table.len())];
            if function == 0 {
                let place = entry(pc, self.table.len());
                let heat = &mut self.heat[place];
                *heat = heat.saturating_add(1);
                if *heat > self.patience {
                    self.translate(console);
                    function = self.table[place];
                }
            }
            if function == 0 {
                if !console.interpret_block() {
                    break;
                }
                continue;
            }
            let before = console.now();
            let why = self.code.enter(function, console);
            let passed = console.now().wrapping_sub(before);
            console.counts.instructions += passed / CYCLES_PER_INSTRUCTION as u64;
            match why {
                WAITS if console.waits_for_memory(console.cpu.pc) => console.idle(),
                STALE => self.forget_block(console.cpu.pc),
                REFUSED if !console.interpret_block() => break,
                _ => {}
            }
        }
        self
    }

    /// Translates the block at the program counter and what it leads to.
    fn translate(&mut self, console: &Console) {
        if self.free + LARGEST_MODULE as u32 > ROOM {
            self.clear();
        }
        let blocks = self.neighbours(console);
        let [ram, cache] = self.memories.map(|at| at as u32);
        let places = Places {
            ram,
            cache,
            table: self.table.as_ptr() as u32,
            calls: bridge::calls(),
        };
        let inside = |pc: u32| blocks.iter().position(|at| *at == pc).map(|i| i as u32);
        let translated: Vec<_> = blocks
            .iter()
            .map_while(|pc| translate::block(console, &places, &inside, *pc))
            .collect();
        if translated.len() != blocks.len() || blocks.is_empty() {
            return;
        }
        let lengths: Vec<u32> = translated.iter().map(|block| block.length).collect();
        let functions: Vec<_> = translated.into_iter().map(|block| block.asm).collect();
        let base = self.free;
        let module = asm::module(&functions, base, false);
        self.free += functions.len() as u32;
        if !self.code.add(&module, self.free) {
            return;
        }
        self.work.blocks += blocks.len() as u64;
        self.work.written += module.len() as u64;
        for (i, (pc, length)) in blocks.iter().zip(&lengths).enumerate() {
            let entry = entry(*pc, self.table.len());
            self.table[entry] = base + i as u32;
            self.work.instructions += u64::from(*length);
            for at in (*pc & !31..*pc + length * 4).step_by(32) {
                if let Some(line) = self.lines.get_mut(line(at)) {
                    *line = true;
                }
            }
        }
        self.modules.push(Module {
            blocks: blocks
                .into_iter()
                .zip(lengths.iter().map(|n| n * 4))
                .collect(),
            base,
        });
    }

    /// The block at the program counter, and those around it that ran at least once and
    /// are not translated yet.
    fn neighbours(&self, console: &Console) -> Vec<u32> {
        let mut found = vec![console.cpu.pc];
        let mut next = 0;
        while let Some(&start) = found.get(next) {
            next += 1;
            for goal in goals(console, start) {
                let known = self.table[entry(goal, self.table.len())] != 0
                    || self.heat[entry(goal, self.table.len())] == 0;
                if !known && !found.contains(&goal) && found.len() < LARGEST_MODULE {
                    found.push(goal);
                }
            }
        }
        found
    }

    fn forget_changed(&mut self, console: &mut Console) {
        if console.changed_code.is_empty() {
            return;
        }
        for at in std::mem::take(&mut console.changed_code) {
            if self.lines.get(line(at)).copied().unwrap_or(false) {
                self.lines[line(at)] = false;
                let at = at & 0x3FFF_FFE0;
                self.forget_modules(|pc, bytes| {
                    let pc = pc & 0x3FFF_FFFF;
                    pc < at + 32 && at < pc + bytes
                });
            }
        }
    }

    fn forget_block(&mut self, pc: u32) {
        self.forget_modules(|at, _| at == pc);
    }

    /// Forgets the modules with a block for which `gone` holds.
    fn forget_modules(&mut self, gone: impl Fn(u32, u32) -> bool) {
        let mut i = 0;
        while i < self.modules.len() {
            if self.modules[i].blocks.iter().any(|&(pc, n)| gone(pc, n)) {
                let module = self.modules.swap_remove(i);
                for &(pc, _) in &module.blocks {
                    let entry = entry(pc, self.table.len());
                    self.table[entry] = 0;
                }
                let end = module.base + module.blocks.len() as u32;
                self.code.forget(module.base, end);
                self.work.cleared += 1;
            } else {
                i += 1;
            }
        }
    }

    /// Forgets all translated code.
    pub fn clear(&mut self) {
        self.forget_modules(|_, _| true);
        self.lines.fill(false);
        self.heat.fill(0);
        self.free = 1;
    }
}

/// Where the block at `start` leads, as far as its code tells, and where a function that
/// it calls comes back to.
fn goals(console: &Console, start: u32) -> Vec<u32> {
    let mut goals = Vec::new();
    let mut pc = start;
    for _ in 0..crate::blocks::LONGEST {
        let Some(code) = console.code_at(pc) else {
            return goals;
        };
        let next = pc.wrapping_add(4);
        let base = if code & 2 != 0 { 0 } else { pc };
        match code >> 26 {
            16 => goals.push(base.wrapping_add((code & 0xFFFC) as i16 as i32 as u32)),
            18 => {
                let to = ((code & 0x03FF_FFFC) << 6) as i32 >> 6;
                goals.push(base.wrapping_add(to as u32));
            }
            _ => {}
        }
        if ends_block(code) {
            if Op(code).rc() && matches!(code >> 26, 16 | 18 | 19) {
                goals.push(next);
            }
            return goals;
        }
        pc = next;
    }
    goals.push(pc);
    goals
}
