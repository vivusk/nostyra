//! Decoded instructions.
//!
//! Opcodes are decoded once and kept, in pages of 1 KiB, separately for ARM and Thumb. A
//! page has one place per opcode and one more at its end that leads into the next page.
//! Places start out as [`decode_here`], which replaces itself; a write to memory that holds
//! code puts it back.

use crate::bios::bios_call;
use crate::console::Console;
use crate::cpu::Time;
use crate::decode_arm::decode_arm;
use crate::decode_thumb::decode_thumb;
use crate::memory::{EWRAM, IWRAM, RAM_END};

pub type Handler = fn(&mut Console, Op, Time) -> Time;

/// The instruction writes R15 or changes what the main loop keeps in registers.
pub const JUMPS: u8 = 1;
/// R15 has to be right before it runs.
pub const NEEDS_PC: u8 = 2;
/// The upper four bits hold a condition, exclusive-or with "always".
pub const ALWAYS: u8 = 14;

/// A decoded instruction. What the letters mean depends on the handler; mostly
/// `a` = destination, `b` = first operand, `c` = second operand.
#[derive(Clone, Copy)]
pub struct Op {
    pub run: Handler,
    pub imm: u32,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub flags: u8,
}

impl Op {
    pub fn new(run: Handler, a: u8, b: u8, c: u8, imm: u32) -> Self {
        Self {
            run,
            imm,
            a,
            b,
            c,
            flags: 0,
        }
    }

    pub fn with(mut self, flags: u8) -> Self {
        self.flags |= flags;
        self
    }

    pub fn when(self, condition: u8) -> Self {
        self.with((condition ^ ALWAYS) << 4)
    }

    #[inline(always)]
    fn condition(self) -> u8 {
        self.flags >> 4 ^ ALWAYS
    }
}

fn undecoded() -> Op {
    Op::new(decode_here, 0, 0, 0, 0).with(JUMPS)
}

const PAGE: u32 = 0x400;
const PAGE_BITS: u32 = 10;
/// Decoded pages are thrown away when there are more than this many places (64 MiB).
const MOST: usize = 4 << 20;
/// Code of this many bytes shares one mark in `marks`.
pub const MARK_BITS: u32 = 7;

/// How opcodes arrive from the memory that the program runs in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fetch {
    /// Least time per opcode.
    pub base: u64,
    /// Time in which the prefetch unit gets another one.
    pub step: u64,
    /// The first two opcodes after a jump.
    pub jump: u64,
    /// How much longer than usual an opcode takes that does not follow the one before.
    pub extra: u64,
    /// After a pause in fetching, the next opcode is ready no earlier than this much after
    /// the present; negative numbers (wrapped) are how far prefetch can get ahead. First
    /// for a pause in general, second for one in which the cartridge was read.
    pub gap: [u64; 2],
}

#[derive(Clone, Copy, Default)]
struct Page {
    /// Where the decoded page begins in `ops`, plus one; ARM and Thumb.
    first: [u32; 2],
    /// The address it was decoded for: RAM has mirrors.
    owner: u32,
}

pub struct Code {
    pub ops: Vec<Op>,
    pages: Vec<Page>,
    /// The entries of `pages` in use.
    used: Vec<u32>,
    /// Address, first place and opcode size (in bits to shift) of the page being run.
    page: u32,
    first: u32,
    shift: u32,
    /// RAM that holds decoded code.
    pub marks: Vec<bool>,
}

impl Code {
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            pages: vec![Page::default(); 0x1000_0000 >> PAGE_BITS],
            used: Vec::new(),
            page: 0,
            first: 0,
            shift: 1,
            marks: vec![false; RAM_END >> MARK_BITS],
        }
    }

    pub fn clear(&mut self) {
        for slot in self.used.drain(..) {
            self.pages[slot as usize] = Page::default();
        }
        self.ops.clear();
        self.marks.fill(false);
        self.page = u32::MAX;
    }

    /// The address of a place in the page being run.
    #[inline(always)]
    pub fn address(&self, at: u32) -> u32 {
        self.page + (at.wrapping_sub(self.first) << self.shift)
    }

    /// The place of an address in the page being run.
    #[inline(always)]
    fn local(&self, address: u32, shift: u32) -> Option<u32> {
        (address & !(PAGE - 1) == self.page && shift == self.shift)
            .then(|| self.first + ((address & (PAGE - 1)) >> shift))
    }

    /// Switches to the page of an address and gives its place.
    #[inline(always)]
    pub fn locate(&mut self, address: u32, thumb: bool) -> u32 {
        let shift = if thumb { 1 } else { 2 };
        match self.local(address, shift) {
            Some(at) => at,
            None => self.locate_page(address, thumb),
        }
    }

    #[inline(never)]
    fn locate_page(&mut self, address: u32, thumb: bool) -> u32 {
        let page = address & !(PAGE - 1);
        // RAM is the same page in all its mirrors. Nothing beyond the cartridge has code;
        // what is read there is open bus and decoded as such.
        let slot = match page >> 24 {
            2 => page & 0x0203_FFFF,
            3 => page & 0x0300_7FFF,
            _ => page & 0x0FFF_FFFF,
        } >> PAGE_BITS;
        let kind = usize::from(thumb);
        if self.ops.len() > MOST {
            self.clear();
        }
        let shift = 2 - kind as u32;
        let places = PAGE >> shift;
        let entry = self.pages[slot as usize];
        if entry.first != [0; 2] && entry.owner != page {
            self.wipe(entry);
        }
        self.pages[slot as usize].owner = page;
        let first = if entry.first[kind] != 0 {
            entry.first[kind] - 1
        } else {
            let first = self.ops.len() as u32;
            self.ops.resize((first + places) as usize, undecoded());
            self.ops.push(Op::new(next_page, 0, 0, 0, 0).with(JUMPS));
            self.pages[slot as usize].first[kind] = first + 1;
            self.used.push(slot);
            first
        };
        (self.page, self.first, self.shift) = (page, first, shift);
        first + ((address & (PAGE - 1)) >> shift)
    }

    /// Decoded instructions know their address, so a page belongs to one mirror at a time.
    fn wipe(&mut self, page: Page) {
        for (kind, first) in page.first.into_iter().enumerate() {
            if first != 0 {
                let start = first as usize - 1;
                self.ops[start..start + (PAGE as usize >> (2 - kind))].fill(undecoded());
            }
        }
    }

    /// Something was written to RAM at `at` (as it lies in `memory`), where code is marked.
    #[inline(never)]
    pub fn forget(&mut self, at: usize, size: usize) {
        let address = if at < EWRAM {
            0x0300_0000 + (at - IWRAM) as u32
        } else {
            0x0200_0000 + (at - EWRAM) as u32
        };
        let slot = (address >> PAGE_BITS) as usize;
        for (kind, known) in self.pages[slot].first.into_iter().enumerate() {
            if known == 0 {
                continue;
            }
            let shift = 2 - kind as u32;
            let offset = address & (PAGE - 1);
            // One more before it: a decoded BL covers two places.
            let start = (offset >> shift).saturating_sub(1);
            let end = (offset + size as u32 - 1).min(PAGE - 1) >> shift;
            for place in start..=end {
                self.ops[(known - 1 + place) as usize] = undecoded();
            }
        }
    }
}

/// Decodes the opcode at this place, and runs it.
fn decode_here(console: &mut Console, _: Op, time: Time) -> Time {
    let at = console.at - 1;
    let address = console.code.address(at);
    let op = if address < 0x4000 {
        Op::new(bios_call, 0, 0, 0, address).with(JUMPS)
    } else if console.cpu.thumb {
        let opcode = console.opcode16(address);
        decode_thumb(console, opcode, address)
    } else {
        let opcode = console.opcode32(address);
        decode_arm(console, opcode, address)
    };
    if let Some(offset) = console.ram_offset(address) {
        console.code.marks[offset >> MARK_BITS] = true;
        console.code.marks[(offset + 3).min(RAM_END - 1) >> MARK_BITS] = true;
    }
    console.code.ops[at as usize] = op;
    console.run_op(op, time)
}

/// Goes on in the page that follows.
fn next_page(console: &mut Console, _: Op, mut time: Time) -> Time {
    let address = console.code.address(console.at - 1);
    console.at = console.code.locate(address, console.cpu.thumb) + 1;
    // The cartridge's address counter has 16 bits (of halfwords): a new block of 128 KiB
    // is no sequential access.
    if address & 0x1_FFFF == 0 && (8..14).contains(&(address >> 24)) {
        time.clock += console.fetch.extra;
    }
    let op = console.code.ops[console.at as usize - 1];
    console.run_op(op, time)
}

impl Console {
    /// Runs an instruction whose fetch is paid for; `at` is already behind it.
    #[inline(always)]
    pub fn run_op(&mut self, op: Op, time: Time) -> Time {
        if op.flags != 0 {
            if op.flags >> 4 != 0 && !self.cpu.passes(op.condition()) {
                return time;
            }
            if op.flags & NEEDS_PC != 0 {
                let ahead = if self.cpu.thumb { 2 } else { 4 };
                self.cpu.r[15] = self.code.address(self.at) + ahead;
            }
        }
        (op.run)(self, op, time)
    }

    /// Runs instructions until the next event.
    pub fn run_cpu(&mut self) {
        let (mut time, mut at, mut fetch) = (self.time, self.at as usize, self.fetch);
        while time.clock < self.next_event {
            let Some(&op) = self.code.ops.get(at) else {
                debug_assert!(false, "outside of any page");
                break;
            };
            at += 1;
            time.clock = (time.clock + fetch.base).max(time.ready);
            time.ready += fetch.step;
            if op.flags == 0 {
                time = (op.run)(self, op, time);
            } else {
                self.at = at as u32;
                time = self.run_op(op, time);
                at = self.at as usize;
                fetch = self.fetch;
            }
        }
        (self.time, self.at) = (time, at as u32);
    }

    /// The address of the next instruction.
    pub fn pc(&self) -> u32 {
        self.code.address(self.at)
    }

    /// Continues at an address, without the time that takes.
    #[inline(always)]
    pub fn enter(&mut self, address: u32) {
        let address = address & if self.cpu.thumb { !1 } else { !3 };
        let old = self.code.page;
        self.at = self.code.locate(address, self.cpu.thumb);
        if old >> 24 != address >> 24 {
            self.choose_fetch();
        }
    }

    /// A jump: the opcodes on their way are thrown away.
    #[inline(always)]
    pub fn jump(&mut self, address: u32, mut time: Time) -> Time {
        self.enter(address);
        time.clock += self.fetch.jump;
        time.ready = time.clock + self.fetch.step;
        time
    }

    /// Like `jump`, but bit 0 of the address chooses ARM or Thumb.
    #[inline(always)]
    pub fn jump_exchange(&mut self, address: u32, time: Time) -> Time {
        self.set_thumb(address & 1 != 0);
        self.jump(address, time)
    }

    #[inline(always)]
    pub fn set_thumb(&mut self, thumb: bool) {
        if self.cpu.thumb != thumb {
            self.cpu.thumb = thumb;
            self.choose_fetch();
        }
    }

    /// The processor did something else than fetch: internal work or data in memory.
    #[inline(always)]
    pub fn after_pause(&self, mut time: Time, cartridge: bool) -> Time {
        let gap = self.fetch.gap[usize::from(cartridge)];
        time.ready = time.ready.max(time.clock.wrapping_add(gap));
        time
    }

    /// Cycles without any memory access.
    #[inline(always)]
    pub fn internal(&self, mut time: Time, cycles: u64) -> Time {
        time.clock += cycles;
        self.after_pause(time, false)
    }
}
