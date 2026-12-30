//! The main processor's translated blocks in a page.

use std::cell::RefCell;
use std::collections::HashMap;

use super::machine::asm::Asm;
use super::machine::bridge::{Code, Places};
use super::machine::{code, ROOM, STUBS};
use super::translate::{Translator, Way};
use super::{Work, INTERPRET};
use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::ee::op::{branches, ends_block, Op, LONGEST};
use crate::suspects::PAGE;

/// How often the interpreter runs a block before it is translated.
const PATIENCE: u8 = if cfg!(test) { 0 } else { 40 };
/// The most blocks in a module.
const LARGEST_MODULE: usize = 128;

const WORDS: usize = PAGE as usize / 4;

/// What is known about a page of main memory, once code ran there.
#[repr(C)]
struct Page {
    /// The function of each address's block; 0 leads out.
    functions: [u32; WORDS],
    /// How often the interpreter ran it.
    heat: [u8; WORDS],
}

const EMPTY: Page = Page {
    functions: [0; WORDS],
    heat: [0; WORDS],
};

struct Pages {
    /// The address of each page's functions, for translated code.
    list: Vec<u32>,
    pages: Vec<Option<Box<Page>>>,
    /// Stands for all pages without code.
    empty: Box<Page>,
}

fn split(pc: u32) -> (usize, usize) {
    ((pc / PAGE) as usize, (pc % PAGE / 4) as usize)
}

impl Pages {
    fn new() -> Self {
        let empty = Box::new(EMPTY);
        let count = RAM_BYTES / PAGE as usize;
        Self {
            list: vec![empty.functions.as_ptr() as u32; count],
            pages: std::iter::repeat_with(|| None).take(count).collect(),
            empty,
        }
    }

    fn page(&self, page: usize) -> &Page {
        self.pages[page].as_deref().unwrap_or(&self.empty)
    }

    fn page_mut(&mut self, page: usize) -> &mut Page {
        let list = &mut self.list[page];
        self.pages[page].get_or_insert_with(|| {
            let new = Box::new(EMPTY);
            *list = new.functions.as_ptr() as u32;
            new
        })
    }

    fn function(&self, pc: u32) -> u32 {
        let (page, word) = split(pc);
        self.page(page).functions[word]
    }

    fn set(&mut self, pc: u32, function: u32) {
        let (page, word) = split(pc);
        self.page_mut(page).functions[word] = function;
    }

    /// The address where the number of the block at `pc` is or will be.
    fn slot(&mut self, pc: u32) -> usize {
        let (page, word) = split(pc);
        (&raw const self.page_mut(page).functions[word]) as usize
    }

    fn heat(&self, pc: u32) -> u8 {
        let (page, word) = split(pc);
        self.page(page).heat[word]
    }

    /// The interpreter is asked for this block once more; whether that is often.
    fn warm(&mut self, pc: u32) -> bool {
        let (page, word) = split(pc);
        let heat = &mut self.page_mut(page).heat[word];
        *heat = heat.saturating_add(1);
        *heat > PATIENCE
    }
}

/// Blocks that were translated together. They go together, too: they call each other
/// directly.
struct Module {
    blocks: Vec<u32>,
    /// The first one's function.
    base: u32,
}

pub struct Blocks {
    code: Code,
    pages: RefCell<Pages>,
    /// By the first function's number.
    modules: HashMap<u32, Module>,
    /// What each block was made from, and its module.
    sources: HashMap<u32, (Vec<u32>, u32)>,
    /// The blocks that begin in a page of main memory or reach into it.
    starts: HashMap<u32, Vec<u32>>,
    /// The next function's number.
    free: u32,
    places: Option<Places>,
    pub work: Work,
}

impl Blocks {
    /// `None` where the page does not help.
    pub fn new() -> Option<Self> {
        let pages = Pages::new();
        let mut asm = Asm::new(Places {
            memory: 0,
            table: 0,
            frame: 0,
            quad: 0,
        });
        asm.leave_unknown();
        Some(Self {
            code: Code::new(asm.into_code())?,
            pages: RefCell::new(pages),
            modules: HashMap::new(),
            sources: HashMap::new(),
            starts: HashMap::new(),
            free: 1,
            places: None,
            work: Work::default(),
        })
    }

    /// Runs the console's slice.
    pub fn run(&mut self, console: &mut Console) {
        let places = self
            .code
            .places(&console.memory, &self.pages.get_mut().list);
        if self.places.replace(places).is_some_and(|old| old != places) {
            self.clear();
        }
        let mut turns = 0u32;
        while console.cpu.slice > 0 {
            if !console.jit.suspects.is_empty() {
                let suspects = console.jit.suspects.take();
                self.look_again(console, suspects);
            }
            let pc = console.cpu.pc;
            if pc as usize >= RAM_BYTES || pc & 3 != 0 {
                console.interpret_block();
                continue;
            }
            let pages = self.pages.get_mut();
            let mut function = pages.function(pc);
            if function == 0 && pages.warm(pc) {
                self.translate(console, places);
                function = self.pages.get_mut().function(pc);
            }
            if function != 0 {
                let why = self.code.enter(function, console);
                if why != INTERPRET {
                    continue;
                }
                // Only one kind of loop is not translated.
                turns = 15;
            }
            let start = console.cpu.pc;
            console.interpret_block();
            turns = if console.cpu.pc == start {
                turns + 1
            } else {
                0
            };
            if turns == 16 {
                console.shorten(start);
                turns = 0;
            }
        }
    }

    /// Translates the block at the program counter and what it leads to.
    fn translate(&mut self, console: &mut Console, places: Places) {
        if self.free + LARGEST_MODULE as u32 > ROOM {
            self.clear();
        }
        let blocks = self.neighbours(console);
        let way = |pc: u32| Way {
            known: blocks.iter().position(|at| *at == pc),
            slot: self.pages.borrow_mut().slot(pc),
        };
        let translated: Vec<_> = blocks
            .iter()
            .map(|pc| Translator::new(console, &STUBS, &way, places).block(*pc))
            .collect();
        let (functions, sources): (Vec<_>, Vec<_>) = translated
            .into_iter()
            .map(|block| (block.code, block.source))
            .unzip();
        let base = self.free;
        let module = code::module(&functions, base, false);
        self.free += functions.len() as u32;
        if !self.code.add(&module, self.free) {
            return;
        }
        self.work.blocks += blocks.len() as u64;
        self.work.written += module.len() as u64;
        for (i, (&pc, source)) in blocks.iter().zip(sources).enumerate() {
            self.pages.get_mut().set(pc, base + i as u32);
            let last = (pc + source.len() as u32 * 4 - 1) / PAGE;
            for page in pc / PAGE..=last {
                console.jit.suspects.watch(page);
                self.starts.entry(page).or_default().push(pc);
            }
            self.work.instructions += source.len() as u64;
            self.sources.insert(pc, (source, base));
        }
        self.modules.insert(base, Module { blocks, base });
    }

    /// The block at the program counter, and those around it that ran at least once and
    /// are not translated yet.
    fn neighbours(&self, console: &Console) -> Vec<u32> {
        let pages = self.pages.borrow();
        let mut found = vec![console.cpu.pc];
        let mut next = 0;
        while let Some(&start) = found.get(next) {
            next += 1;
            for goal in goals(console, start) {
                if goal as usize >= RAM_BYTES || goal & 3 != 0 {
                    continue;
                }
                let wanted = pages.function(goal) == 0 && pages.heat(goal) != 0;
                if wanted && !found.contains(&goal) && found.len() < LARGEST_MODULE {
                    found.push(goal);
                }
            }
        }
        found
    }

    /// Forgets the modules with blocks in these pages whose code is another one now.
    fn look_again(&mut self, console: &Console, pages: Vec<u32>) {
        for page in pages {
            let blocks = self.starts.get(&page).into_iter().flatten();
            let mut gone: Vec<u32> = blocks
                .filter_map(|pc| {
                    let (source, module) = self.sources.get(pc)?;
                    let mut codes = source.iter().zip((*pc..).step_by(4));
                    codes
                        .any(|(&code, pc)| console.code_at(pc) != code)
                        .then_some(*module)
                })
                .collect();
            gone.sort_unstable();
            gone.dedup();
            for module in gone {
                self.forget(module);
            }
        }
    }

    fn forget(&mut self, module: u32) {
        let Some(module) = self.modules.remove(&module) else {
            return;
        };
        for pc in &module.blocks {
            self.pages.get_mut().set(*pc, 0);
            let Some((source, _)) = self.sources.remove(pc) else {
                continue;
            };
            let last = (pc + source.len() as u32 * 4 - 1) / PAGE;
            for page in pc / PAGE..=last {
                if let Some(blocks) = self.starts.get_mut(&page) {
                    blocks.retain(|other| other != pc);
                }
            }
        }
        let end = module.base + module.blocks.len() as u32;
        self.code.forget(module.base, end);
        self.work.dropped += module.blocks.len() as u64;
    }

    /// Forgets all translated code.
    fn clear(&mut self) {
        self.code.forget(1, self.free);
        self.modules.clear();
        self.sources.clear();
        self.starts.clear();
        let pages = self.pages.get_mut();
        for page in pages.pages.iter_mut().flatten() {
            **page = EMPTY;
        }
        self.free = 1;
        self.work.cleared += 1;
    }
}

/// Where the block at `start` leads, as far as its code tells, and where a function that
/// it calls comes back to.
fn goals(console: &Console, start: u32) -> Vec<u32> {
    let mut pc = start;
    for _ in 0..LONGEST {
        let code = console.code_at(pc);
        let (op, after) = (Op(code), pc.wrapping_add(8));
        if branches(code) {
            return match op.kind() {
                0 if op.function() == 9 => vec![after],
                0 => Vec::new(),
                2 => vec![op.far(pc)],
                3 => vec![op.far(pc), after],
                _ => vec![op.near(pc), after],
            };
        }
        pc = pc.wrapping_add(4);
        if ends_block(code) {
            break;
        }
    }
    vec![pc]
}
