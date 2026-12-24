//! The fast path of the GSU: runs decoded steps.
//!
//! Does exactly what the interpreter in `gsu_opcodes` does, clock for clock, but only while
//! the GSU owns both memories and code comes either from filled cache lines or straight from
//! the ROM. It hands back at anything else.

use crate::chips::gsu::{Gsu, Memory};
use crate::chips::gsu_blocks::Blocks;
use crate::chips::gsu_decoder::{Action, Step};
use crate::chips::gsu_memory::FIRST_RAM_BANK;

/// Bytes of the instruction cache.
const CACHE_BYTES: u16 = 512;

impl Gsu {
    /// Runs steps from where the pipeline stands, if it holds an instruction to start from.
    #[inline(always)]
    pub(super) fn try_steps(&mut self, memory: &mut Memory, until: i32) {
        let pc = self.r[15];
        let plain = self.alt | self.source | self.target | u8::from(self.with) == 0
            && self.next_pc == pc.wrapping_add(1)
            && self.program_bank < FIRST_RAM_BANK
            && !self.cache_uploaded;
        if !plain || self.pipeline != self.rom_byte(memory, self.program_bank, pc) {
            return;
        }
        // Lent out so that the steps can be read while they change everything else.
        let mut blocks = std::mem::take(&mut self.blocks);
        if self.fetches::<true>(pc) {
            self.run_steps::<true>(&mut blocks, memory, until);
        } else if self.fetches::<false>(pc) {
            self.run_steps::<false>(&mut blocks, memory, until);
        }
        self.blocks = blocks;
    }

    /// Whether the byte at `address` comes from a filled cache line or, without `CACHED`,
    /// from the ROM without touching the cache.
    #[inline(always)]
    fn fetches<const CACHED: bool>(&self, address: u16) -> bool {
        let at = address.wrapping_sub(self.cache_base);
        if CACHED {
            at < CACHE_BYTES && self.cache_valid >> (at >> 4) & 1 != 0
        } else {
            at >= CACHE_BYTES
        }
    }

    /// The first steps of a block that starts at `pc` for which `fetches` holds.
    #[inline(always)]
    fn usable<'a, const CACHED: bool>(&self, pc: u16, steps: &'a [Step]) -> &'a [Step] {
        let end = steps.last().map_or(pc, |step| step.after);
        let first = usize::from(pc.wrapping_sub(self.cache_base));
        let last = first + usize::from(end.wrapping_sub(pc));
        let whole = if CACHED {
            let lines = (2u64 << (last >> 4 & 63)).wrapping_sub(1 << (first >> 4 & 63));
            last < usize::from(CACHE_BYTES) && u64::from(self.cache_valid) & lines == lines
        } else {
            first >= usize::from(CACHE_BYTES) && last <= 0xFFFF
        };
        if whole {
            return steps;
        }
        let count = steps
            .iter()
            .take_while(|step| self.fetches::<CACHED>(step.after))
            .count();
        &steps[..count]
    }

    /// Runs steps until `until` or until something is left to the interpreter. All code
    /// comes from the cache or, without `CACHED`, all of it straight from the ROM.
    #[inline(never)]
    fn run_steps<const CACHED: bool>(
        &mut self,
        blocks: &mut Blocks,
        memory: &mut Memory,
        until: i32,
    ) {
        // `pc` is the instruction in the pipeline and `next` what follows it: the byte
        // behind, or a jump target if the instruction sits in a delay slot.
        let mut pc = self.r[15];
        let mut next;
        let mut clock = self.clock;
        let bank = self.program_bank;
        let fetch = if CACHED { self.cycle } else { self.access };

        /// Runs code that keeps the time in `self.clock`.
        macro_rules! timed {
            ($body:expr) => {{
                self.clock = clock;
                let value = $body;
                clock = self.clock;
                value
            }};
        }

        'blocks: loop {
            next = pc.wrapping_add(1);
            let steps = blocks.at(bank, pc, |address| self.rom_byte(memory, bank, address));
            let mut steps = self.usable::<CACHED>(pc, steps);
            if steps.is_empty() {
                break;
            }
            // Where to go behind the last step; set to a jump's target in its delay slot.
            let mut target = None;
            let mut index = 0;
            while let Some(step) = steps.get(index) {
                index += 1;
                let start = if CACHED {
                    clock
                } else {
                    clock.max(self.rom_ready)
                };
                // The opcode behind the prefixes has to begin in time, too.
                let late = step.prefixes > 0 && start + fetch * i32::from(step.prefixes) >= until;
                if clock >= until || late {
                    let block_pc = pc;
                    pc = step.after.wrapping_sub(u16::from(step.length));
                    next = target.unwrap_or(pc.wrapping_add(1));
                    if target.is_none() {
                        blocks.suspend(bank, block_pc, pc, index - 1);
                    }
                    break 'blocks;
                }
                let before = clock;
                clock = start + fetch * i32::from(step.length);
                let source = self.r[usize::from(step.source & 15)];
                macro_rules! register {
                    () => {
                        self.r[usize::from(step.register & 15)]
                    };
                }
                macro_rules! put {
                    ($value:expr) => {{
                        let value: u16 = $value;
                        self.r[usize::from(step.target & 15)] = value;
                        if step.target == 14 {
                            timed!(self.load_rom_buffer(memory));
                        }
                    }};
                }
                macro_rules! result {
                    ($value:expr) => {{
                        let value: u16 = $value;
                        (self.zero, self.sign) = (value, value);
                        put!(value);
                    }};
                }
                macro_rules! byte_result {
                    ($value:expr) => {{
                        let value: u16 = $value;
                        (self.zero, self.sign) = (value, value << 8);
                        put!(value);
                    }};
                }
                macro_rules! jump {
                    ($target:expr) => {{
                        let to: u16 = $target;
                        let slot = steps.get(index..=index).filter(|_| step.has_slot);
                        let Some(slot) = slot.filter(|_| self.fetches::<CACHED>(to)) else {
                            (pc, next) = (step.after, to);
                            break 'blocks;
                        };
                        steps = slot;
                        index = 0;
                        target = Some(to);
                        continue;
                    }};
                }
                macro_rules! branch {
                    ($taken:expr) => {
                        if $taken {
                            jump!(step.after.wrapping_add(step.value));
                        }
                    };
                }
                match step.action {
                    Action::Slow | Action::Nop => {}
                    Action::Cache => {
                        if self.cache_base != step.after & 0xFFF0 {
                            // Not run at all: the interpreter does it.
                            clock = before;
                            pc = step.after.wrapping_sub(u16::from(step.length));
                            next = pc.wrapping_add(1);
                            break 'blocks;
                        }
                    }
                    Action::Always => jump!(step.after.wrapping_add(step.value)),
                    Action::GreaterEqual => branch!((self.sign & 0x8000 != 0) == self.overflow),
                    Action::Less => branch!((self.sign & 0x8000 != 0) != self.overflow),
                    Action::NotEqual => branch!(self.zero != 0),
                    Action::Equal => branch!(self.zero == 0),
                    Action::Plus => branch!(self.sign & 0x8000 == 0),
                    Action::Minus => branch!(self.sign & 0x8000 != 0),
                    Action::CarryClear => branch!(!self.carry),
                    Action::CarrySet => branch!(self.carry),
                    Action::OverflowClear => branch!(!self.overflow),
                    Action::OverflowSet => branch!(self.overflow),
                    Action::Loop => {
                        let left = self.r[12].wrapping_sub(1);
                        self.r[12] = left;
                        (self.zero, self.sign) = (left, left);
                        if left != 0 {
                            jump!(self.r[13]);
                        }
                    }
                    Action::Jump => jump!(register!()),
                    Action::JumpConstant => jump!(step.value),
                    Action::Link => self.r[11] = step.after.wrapping_add(step.value),
                    Action::Move => put!(source),
                    Action::MoveFlags => {
                        let value = register!();
                        self.overflow = value & 0x80 != 0;
                        result!(value);
                    }
                    Action::Lsr => {
                        self.carry = source & 1 != 0;
                        result!(source >> 1);
                    }
                    Action::Asr => {
                        self.carry = source & 1 != 0;
                        result!((source as i16 >> 1) as u16);
                    }
                    Action::Div2 => {
                        self.carry = source & 1 != 0;
                        result!(if source == 0xFFFF {
                            0
                        } else {
                            (source as i16 >> 1) as u16
                        });
                    }
                    Action::Rol => {
                        let carry = std::mem::replace(&mut self.carry, source & 0x8000 != 0);
                        result!(source << 1 | u16::from(carry));
                    }
                    Action::Ror => {
                        let carry = std::mem::replace(&mut self.carry, source & 1 != 0);
                        result!(source >> 1 | u16::from(carry) << 15);
                    }
                    Action::Swap => result!(source.swap_bytes()),
                    Action::Not => result!(!source),
                    Action::SignExtend => result!(source as i8 as u16),
                    Action::LowByte => byte_result!(source & 0xFF),
                    Action::HighByte => byte_result!(source >> 8),
                    Action::Merge => {
                        let value = self.r[7] & 0xFF00 | self.r[8] >> 8;
                        put!(value);
                        self.set_merge_flags(value);
                    }
                    Action::Add => result!(self.sum(source, register!(), false)),
                    Action::AddConstant => result!(self.sum(source, step.value, false)),
                    Action::AddCarry => result!(self.sum(source, register!(), self.carry)),
                    Action::AddCarryConstant => result!(self.sum(source, step.value, self.carry)),
                    Action::Subtract => result!(self.difference(source, register!(), false)),
                    Action::SubtractConstant => result!(self.difference(source, step.value, false)),
                    Action::SubtractBorrow => {
                        result!(self.difference(source, register!(), !self.carry));
                    }
                    Action::Compare => {
                        let value = self.difference(source, register!(), false);
                        (self.zero, self.sign) = (value, value);
                    }
                    Action::And => result!(source & register!()),
                    Action::AndConstant => result!(source & step.value),
                    Action::AndNot => result!(source & !register!()),
                    Action::AndNotConstant => result!(source & !step.value),
                    Action::Or => result!(source | register!()),
                    Action::OrConstant => result!(source | step.value),
                    Action::Xor => result!(source ^ register!()),
                    Action::XorConstant => result!(source ^ step.value),
                    Action::Multiply | Action::MultiplyConstant => {
                        let right = if step.action == Action::Multiply {
                            register!()
                        } else {
                            step.value
                        };
                        clock += self.short_multiply;
                        result!((i16::from(source as i8) * i16::from(right as i8)) as u16);
                    }
                    Action::MultiplyUnsigned | Action::MultiplyUnsignedConstant => {
                        let right = if step.action == Action::MultiplyUnsigned {
                            register!()
                        } else {
                            step.value
                        };
                        clock += self.short_multiply;
                        result!((source & 0xFF) * (right & 0xFF));
                    }
                    Action::MultiplyHigh | Action::MultiplyLong => {
                        let product = i32::from(source as i16) * i32::from(self.r[6] as i16);
                        clock += self.long_multiply;
                        if step.action == Action::MultiplyLong {
                            self.r[4] = product as u16;
                        }
                        self.carry = product & 0x8000 != 0;
                        result!((product >> 16) as u16);
                    }
                    Action::Increment => result!(register!().wrapping_add(1)),
                    Action::Decrement => result!(register!().wrapping_sub(1)),
                    Action::SetConstant => put!(step.value),
                    Action::LoadByte => put!(timed!(self.load_byte(memory, register!()))),
                    Action::LoadWord => put!(timed!(self.load_word(memory, register!()))),
                    Action::LoadDirect => put!(timed!(self.load_word(memory, step.value))),
                    Action::StoreByte => {
                        self.ram_address = register!();
                        timed!(self.store_byte(memory, self.ram_address, source as u8));
                    }
                    Action::StoreWord => {
                        self.ram_address = register!();
                        timed!(self.store_word(memory, self.ram_address, source));
                    }
                    Action::StoreDirect => {
                        self.ram_address = step.value;
                        timed!(self.store_word(memory, step.value, register!()));
                    }
                    Action::StoreBack => timed!(self.store_word(memory, self.ram_address, source)),
                    Action::RomByte => {
                        clock = clock.max(self.rom_ready);
                        put!(u16::from(self.rom_buffer));
                    }
                    Action::RomHighByte => {
                        clock = clock.max(self.rom_ready);
                        put!(u16::from(self.rom_buffer) << 8 | source & 0xFF);
                    }
                    Action::RomLowByte => {
                        clock = clock.max(self.rom_ready);
                        put!(source & 0xFF00 | u16::from(self.rom_buffer));
                    }
                    Action::RomSignedByte => {
                        clock = clock.max(self.rom_ready);
                        put!(self.rom_buffer as i8 as u16);
                    }
                    Action::RomColor => {
                        clock = clock.max(self.rom_ready);
                        self.set_color(self.rom_buffer);
                    }
                    Action::Color => self.set_color(source as u8),
                    Action::Plot => timed!(self.plot(memory)),
                }
            }
            pc = target.unwrap_or_else(|| steps.last().map_or(pc, |step| step.after));
        }
        self.r[15] = pc;
        self.pipeline = self.rom_byte(memory, bank, pc);
        (self.next_pc, self.clock) = (next, clock);
    }
}
