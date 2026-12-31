//! Runs decoded blocks of the CPU.

use crate::code::{DATA_MISS, ELSEWHERE, LONGEST_BYTES};
use crate::console::Console;
use crate::cpu::{exception, status, Fault};
use crate::memory::{mark, RAM};
use crate::op::{Kind, Op};

/// Bits of a segment-0 address (less 0x80000000) that have to be 0 for a quick access.
const OUTSIDE: u32 = !(RAM as u32 - 1);

/// Where the block that runs comes from, and where it goes. Its instructions are told by their
/// places in the decoded code.
#[derive(Clone, Copy, Default)]
pub struct Way {
    /// Its first instruction.
    start: usize,
    /// What the address of the instruction at place 0 would be.
    zero: u32,
    /// The address where it goes on.
    pub next: u32,
    /// The instruction in the slot of a jump.
    slot: usize,
}

/// What comes after an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum After {
    Next,
    /// The block is over.
    End,
    /// The CPU is somewhere else already.
    Left,
    /// The quick way does not know this case. Nothing has been done.
    Rare,
}

/// Whether only the long way knows this kind.
const fn is_rare(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Undecoded
            | Kind::Idle
            | Kind::IdleJump
            | Kind::Trap
            | Kind::TrapImm
            | Kind::Raise
            | Kind::MoveFromCop0
            | Kind::MoveFromCop0Long
            | Kind::MoveToCop0
            | Kind::MoveToCop0Long
            | Kind::Cop0
            | Kind::Cache
            | Kind::LoadLinked
            | Kind::LoadLinkedDouble
            | Kind::LoadWordLeft
            | Kind::LoadWordRight
            | Kind::LoadDoubleLeft
            | Kind::LoadDoubleRight
            | Kind::StoreWordLeft
            | Kind::StoreWordRight
            | Kind::StoreDoubleLeft
            | Kind::StoreDoubleRight
            | Kind::StoreConditional
            | Kind::StoreConditionalDouble
            | Kind::MoveToFpuControl
            | Kind::Fpu
            | Kind::Cop2
    )
}

impl Console {
    /// Runs until the next event.
    pub(crate) fn run_cpu(&mut self) {
        while self.clock < self.next_event {
            let start = self.cpu.pc;
            let offset = start.wrapping_sub(0x8000_0000);
            let (at, block) = if offset & (OUTSIDE | 3) == 0 {
                let at = offset as usize >> 2;
                let mut block = self.code.block(at);
                if block == 0 {
                    self.before_reading(at * 4, LONGEST_BYTES);
                    block = self.code.decode_block(&mut self.ram, at);
                }
                self.clock += self.caches.fetch(offset, u32::from(block & 63).max(1) * 4);
                if block == 0 {
                    match self.find_block(start) {
                        Some(found) => found,
                        None => continue,
                    }
                } else {
                    (at, block)
                }
            } else {
                match self.find_block(start) {
                    Some(found) => found,
                    None => continue,
                }
            };
            self.run_block(start, at, u32::from(block & 63));
            self.clock += u64::from(block >> 6);
            self.profile.count((block & 63).into());
        }
    }

    /// Gets the block at an address that is mapped, not cached or not in RAM.
    #[inline(never)]
    fn find_block(&mut self, start: u32) -> Option<(usize, u16)> {
        // Nearly always it is on a mapped page and known already.
        if let (0, Ok(physical)) = (start & 3, self.cpu.translate(start, false)) {
            if crate::cpu::is_ram(physical) && start >> 29 != 5 {
                let at = physical as usize >> 2;
                let block = self.code.block(at);
                if block != 0 {
                    self.clock += self.caches.fetch(physical, u32::from(block & 63) * 4);
                    return Some((at, block));
                }
            }
        }
        self.put_block_together(start)
    }

    #[inline(never)]
    fn put_block_together(&mut self, start: u32) -> Option<(usize, u16)> {
        let mut opcodes = [0; 34];
        // The time when each of them had arrived.
        let mut times = [0; 34];
        let mut count = 0;
        let mut wanted = opcodes.len();
        while count < wanted {
            let address = start.wrapping_add(count as u32 * 4);
            let code = if address & 3 != 0 {
                Some(exception::ADDRESS_LOAD)
            } else {
                match self.cpu.translate(address, false) {
                    Ok(physical) => {
                        // All of a page in RAM can use the usual blocks.
                        if count == 0 && crate::cpu::is_ram(physical) && address >> 29 != 5 {
                            let at = physical as usize >> 2;
                            let mut block = self.code.block(at);
                            if block == 0 {
                                self.before_reading(at * 4, LONGEST_BYTES);
                                block = self.code.decode_block(&mut self.ram, at);
                            }
                            if block != 0 {
                                let bytes = u32::from(block & 63) * 4;
                                self.clock += self.caches.fetch(physical, bytes);
                                return Some((at, block));
                            }
                            // Only the jump and its slot.
                            wanted = 2;
                        }
                        None
                    }
                    Err(code) => Some(code),
                }
            };
            if let Some(code) = code {
                if count > 0 {
                    break;
                }
                self.note_bad_address(address, code);
                self.raise(code, address, false);
                return None;
            }
            match self.load_slowly(address, 4, self.clock) {
                Ok(opcode) => opcodes[count] = opcode as u32,
                Err(_) => break,
            }
            times[count] = self.clock;
            count += 1;
        }
        let block = self.code.decode_elsewhere(&opcodes[..count]);
        if block & 63 == 0 {
            // A jump whose slot cannot be fetched: that is the exception to raise.
            let address = start.wrapping_add(4);
            let code = self.cpu.translate(address, false).err();
            let code = code.unwrap_or(exception::ADDRESS_LOAD);
            self.note_bad_address(address, code);
            self.raise(code, address, true);
            return None;
        }
        // Those behind the block were only looked at to see where it ends.
        self.clock = times[usize::from(block & 63) - 1];
        Some((ELSEWHERE, block))
    }

    #[inline(always)]
    fn run_block(&mut self, start: u32, at: usize, length: u32) {
        let end = at + length as usize;
        self.way = Way {
            start: at,
            zero: start.wrapping_sub(at as u32 * 4),
            next: start.wrapping_add(length * 4),
            slot: usize::MAX,
        };
        #[cfg(not(target_arch = "wasm32"))]
        crate::chain::run(self, at, end);
        #[cfg(target_arch = "wasm32")]
        {
            let mut at = at;
            while at < end {
                let op = self.code.op(at);
                let kind = Kind::new(op as u8);
                match self.one::<false>(kind, Op::from_bits(kind, op), at) {
                    After::Next => at += 1,
                    After::End => break,
                    After::Left | After::Rare => return,
                }
            }
            self.cpu.pc = self.way.next;
        }
    }

    /// Runs an instruction of this kind, which is at this place of the decoded code. With
    /// `QUICK` it leaves alone what is rare and needs functions of its own.
    #[inline(always)]
    pub(crate) fn one<const QUICK: bool>(&mut self, kind: Kind, op: Op, at: usize) -> After {
        {
            if QUICK && is_rare(kind) {
                return After::Rare;
            }
            // Its address.
            macro_rules! here {
                () => {
                    self.way.zero.wrapping_add(at as u32 * 4)
                };
            }
            // The time of this instruction, near enough.
            macro_rules! now {
                () => {
                    self.clock + (at - self.way.start) as u64
                };
            }
            macro_rules! a {
                () => {
                    self.cpu.r[usize::from(op.a & 63)]
                };
            }
            macro_rules! b {
                () => {
                    self.cpu.r[usize::from(op.b & 63)]
                };
            }
            macro_rules! set {
                ($value:expr) => {{
                    let value: u64 = $value;
                    self.cpu.r[usize::from(op.c & 63)] = value;
                }};
            }
            // 32-bit results are kept with their sign in the upper half.
            macro_rules! set32 {
                ($value:expr) => {{
                    let value: u32 = $value;
                    set!(value as i32 as u64)
                }};
            }
            macro_rules! imm64 {
                () => {
                    op.imm as i32 as u64
                };
            }
            macro_rules! branch {
                ($condition:expr) => {{
                    self.way.slot = at + 1;
                    if $condition {
                        self.way.next = here!().wrapping_add(op.imm);
                    }
                }};
            }
            // Without the jump, the slot is left out as well. It ends the block.
            macro_rules! branch_likely {
                ($condition:expr) => {{
                    if $condition {
                        self.way.slot = at + 1;
                        self.way.next = here!().wrapping_add(op.imm);
                    } else {
                        return After::End;
                    }
                }};
            }
            macro_rules! link {
                () => {
                    if op.c == 31 {
                        self.cpu.r[31] = here!().wrapping_add(8) as i32 as u64;
                    }
                };
            }
            macro_rules! fault {
                ($code:expr) => {{
                    let code = $code;
                    if !QUICK {
                        self.raise(code, here!(), self.way.slot == at);
                        return After::Left;
                    }
                    let _: u32 = code;
                    return After::Rare;
                }};
            }
            macro_rules! load {
                ($size:literal, $read:ident) => {{
                    let address = (a!() as u32).wrapping_add(op.imm);
                    let offset = address.wrapping_sub(0x8000_0000);
                    if offset & (OUTSIDE | ($size - 1)) == 0 {
                        if QUICK && self.ram.marks_at(offset) & mark::AWAY != 0 {
                            return After::Rare;
                        }
                        if !self.caches.has(offset) {
                            self.clock += DATA_MISS;
                        }
                        if !QUICK {
                            self.before_read(offset);
                        }
                        self.ram.$read(offset).into()
                    } else if QUICK {
                        return After::Rare;
                    } else {
                        match self.load_slowly(address, $size, now!()) {
                            Ok(value) => value,
                            Err(code) => fault!(code),
                        }
                    }
                }};
            }
            macro_rules! store {
                ($size:literal, $write:ident, $kind:ty, $value:expr) => {{
                    let address = (a!() as u32).wrapping_add(op.imm);
                    let value: u64 = $value;
                    let offset = address.wrapping_sub(0x8000_0000);
                    if offset & (OUTSIDE | ($size - 1)) == 0 {
                        if QUICK && self.ram.marks_at(offset) != 0 {
                            return After::Rare;
                        }
                        if !self.caches.has(offset) {
                            self.clock += DATA_MISS;
                        }
                        if !QUICK {
                            self.before_write(offset);
                        }
                        self.ram.$write(offset, value as $kind);
                    } else if QUICK {
                        return After::Rare;
                    } else if let Err(code) = self.store_slowly(address, $size, value, now!()) {
                        fault!(code);
                    }
                }};
            }
            macro_rules! need_fpu {
                () => {
                    if self.cpu.status() & status::CU1 == 0 {
                        fault!(exception::COPROCESSOR | 1 << 8);
                    }
                };
            }
            macro_rules! arithmetic {
                ($quick:ident, $any:ident, $operation:literal) => {{
                    need_fpu!();
                    if QUICK {
                        if !self.cpu.fpu.$quick::<$operation>(op.a, op.b, op.c, op.imm) {
                            return After::Rare;
                        }
                    } else if self
                        .cpu
                        .fpu
                        .$any::<$operation>(op.a, op.b, op.c, op.imm)
                        .is_err()
                    {
                        fault!(exception::FPU);
                    }
                }};
            }
            macro_rules! add_or_trap {
                ($kind:ty, $method:ident, $right:expr) => {
                    match (a!() as $kind).$method($right as $kind) {
                        Some(sum) => set!(sum as u64),
                        None => fault!(exception::OVERFLOW),
                    }
                };
            }

            match kind {
                Kind::Undecoded => {
                    // Written over by this very block: go on with what is there now.
                    self.cpu.pc = here!();
                    if self.way.slot == at {
                        // The jump again, with its new slot.
                        self.cpu.pc = self.cpu.pc.wrapping_sub(4);
                    }
                    return After::Left;
                }
                Kind::Nop => {}
                Kind::Set => set!(imm64!()),
                Kind::Move => set!(a!()),
                Kind::AddImm => set32!((a!() as u32).wrapping_add(op.imm)),
                Kind::AddImmTrap => add_or_trap!(i32, checked_add, op.imm),
                Kind::AddImm64 => set!(a!().wrapping_add(imm64!())),
                Kind::AddImm64Trap => add_or_trap!(i64, checked_add, imm64!()),
                Kind::SltImm => set!(((a!() as i64) < imm64!() as i64).into()),
                Kind::SltuImm => set!((a!() < imm64!()).into()),
                Kind::AndImm => set!(a!() & u64::from(op.imm)),
                Kind::OrImm => set!(a!() | u64::from(op.imm)),
                Kind::XorImm => set!(a!() ^ u64::from(op.imm)),
                Kind::Add => set32!((a!() as u32).wrapping_add(b!() as u32)),
                Kind::AddTrap => add_or_trap!(i32, checked_add, b!()),
                Kind::Sub => set32!((a!() as u32).wrapping_sub(b!() as u32)),
                Kind::SubTrap => add_or_trap!(i32, checked_sub, b!()),
                Kind::Add64 => set!(a!().wrapping_add(b!())),
                Kind::Add64Trap => add_or_trap!(i64, checked_add, b!()),
                Kind::Sub64 => set!(a!().wrapping_sub(b!())),
                Kind::Sub64Trap => add_or_trap!(i64, checked_sub, b!()),
                Kind::And => set!(a!() & b!()),
                Kind::Or => set!(a!() | b!()),
                Kind::Xor => set!(a!() ^ b!()),
                Kind::Nor => set!(!(a!() | b!())),
                Kind::Slt => set!(((a!() as i64) < b!() as i64).into()),
                Kind::Sltu => set!((a!() < b!()).into()),
                Kind::ShiftLeft => set32!((b!() as u32) << (op.imm & 31)),
                Kind::ShiftRight => set32!(b!() as u32 >> (op.imm & 31)),
                // The upper half moves in, unlike in the manual.
                Kind::ShiftRightSigned => set32!((b!() >> (op.imm & 31)) as u32),
                Kind::ShiftLeftBy => set32!((b!() as u32) << (a!() & 31)),
                Kind::ShiftRightBy => set32!(b!() as u32 >> (a!() & 31)),
                Kind::ShiftRightSignedBy => set32!((b!() >> (a!() & 31)) as u32),
                Kind::ShiftLeft64 => set!(b!() << (op.imm & 63)),
                Kind::ShiftRight64 => set!(b!() >> (op.imm & 63)),
                Kind::ShiftRightSigned64 => set!((b!() as i64 >> (op.imm & 63)) as u64),
                Kind::ShiftLeft64By => set!(b!() << (a!() & 63)),
                Kind::ShiftRight64By => set!(b!() >> (a!() & 63)),
                Kind::ShiftRightSigned64By => set!((b!() as i64 >> (a!() & 63)) as u64),
                Kind::Mult => {
                    let product = i64::from(a!() as i32) * i64::from(b!() as i32);
                    self.cpu.lo = product as i32 as u64;
                    self.cpu.hi = (product >> 32) as u64;
                }
                Kind::Multu => {
                    let product = u64::from(a!() as u32) * u64::from(b!() as u32);
                    self.cpu.lo = product as i32 as u64;
                    self.cpu.hi = (product as i64 >> 32) as u64;
                }
                Kind::Div => {
                    let (x, y) = (a!() as i32, b!() as i32);
                    (self.cpu.lo, self.cpu.hi) = if y == 0 {
                        (if x < 0 { 1 } else { u64::MAX }, x as u64)
                    } else {
                        (x.wrapping_div(y) as u64, x.wrapping_rem(y) as u64)
                    };
                }
                Kind::Divu => {
                    let (x, y) = (a!() as u32, b!() as u32);
                    (self.cpu.lo, self.cpu.hi) = match x.checked_div(y) {
                        None => (u64::MAX, x as i32 as u64),
                        Some(quotient) => (quotient as i32 as u64, (x % y) as i32 as u64),
                    };
                }
                Kind::Mult64 => {
                    let product = i128::from(a!() as i64) * i128::from(b!() as i64);
                    self.cpu.lo = product as u64;
                    self.cpu.hi = (product >> 64) as u64;
                }
                Kind::Mult64u => {
                    let product = u128::from(a!()) * u128::from(b!());
                    self.cpu.lo = product as u64;
                    self.cpu.hi = (product >> 64) as u64;
                }
                Kind::Div64 => {
                    let (x, y) = (a!() as i64, b!() as i64);
                    (self.cpu.lo, self.cpu.hi) = if y == 0 {
                        (if x < 0 { 1 } else { u64::MAX }, x as u64)
                    } else {
                        (x.wrapping_div(y) as u64, x.wrapping_rem(y) as u64)
                    };
                }
                Kind::Div64u => {
                    let (x, y) = (a!(), b!());
                    (self.cpu.lo, self.cpu.hi) = match x.checked_div(y) {
                        None => (u64::MAX, x),
                        Some(quotient) => (quotient, x % y),
                    };
                }
                Kind::MoveFromHi => set!(self.cpu.hi),
                Kind::MoveFromLo => set!(self.cpu.lo),
                Kind::MoveToHi => self.cpu.hi = a!(),
                Kind::MoveToLo => self.cpu.lo = a!(),
                Kind::Jump | Kind::JumpLink => {
                    self.way.slot = at + 1;
                    self.way.next = here!().wrapping_add(4) & 0xF000_0000 | op.imm;
                    link!();
                }
                Kind::JumpRegister => {
                    self.way.slot = at + 1;
                    self.way.next = a!() as u32;
                }
                Kind::JumpRegisterLink => {
                    self.way.slot = at + 1;
                    self.way.next = a!() as u32;
                    set32!(here!().wrapping_add(8));
                }
                Kind::BranchEqual => branch!(a!() == b!()),
                Kind::BranchNotEqual => branch!(a!() != b!()),
                Kind::BranchNotPositive => branch!(a!() as i64 <= 0),
                Kind::BranchPositive => branch!(a!() as i64 > 0),
                Kind::BranchNegative => {
                    branch!((a!() as i64) < 0);
                    link!();
                }
                Kind::BranchNotNegative => {
                    branch!(a!() as i64 >= 0);
                    link!();
                }
                Kind::BranchEqualLikely => branch_likely!(a!() == b!()),
                Kind::BranchNotEqualLikely => branch_likely!(a!() != b!()),
                Kind::BranchNotPositiveLikely => branch_likely!(a!() as i64 <= 0),
                Kind::BranchPositiveLikely => branch_likely!(a!() as i64 > 0),
                Kind::BranchNegativeLikely => {
                    let holds = (a!() as i64) < 0;
                    link!();
                    branch_likely!(holds);
                }
                Kind::BranchNotNegativeLikely => {
                    let holds = a!() as i64 >= 0;
                    link!();
                    branch_likely!(holds);
                }
                Kind::BranchFpu => {
                    need_fpu!();
                    let holds = self.cpu.fpu.condition() == (op.b != 0);
                    if op.c == 0 {
                        branch!(holds);
                    } else {
                        branch_likely!(holds);
                    }
                }
                Kind::Idle | Kind::IdleJump => {
                    self.way.slot = at + 1;
                    let here = here!();
                    self.way.next = if kind == Kind::Idle {
                        here
                    } else {
                        here.wrapping_add(4) & 0xF000_0000 | op.imm
                    };
                    // On the way to the loop, it is a jump like any other.
                    if at == self.way.start && self.way.next == here && self.next_event != u64::MAX
                    {
                        let until = self.clock.max(self.next_event);
                        self.profile.count_idle(until - self.clock);
                        self.clock = until;
                    }
                }
                Kind::Trap | Kind::TrapImm => {
                    let x = a!();
                    let y = if kind == Kind::Trap { b!() } else { imm64!() };
                    let holds = match op.c {
                        0 => x as i64 >= y as i64,
                        1 => x >= y,
                        2 => (x as i64) < y as i64,
                        3 => x < y,
                        4 => x == y,
                        _ => x != y,
                    };
                    if holds {
                        fault!(exception::TRAP);
                    }
                }
                Kind::Raise => fault!(op.a.into()),
                Kind::MoveFromCop0 => {
                    let value = self.read_cop0(op.a, now!());
                    set32!(value as u32);
                }
                Kind::MoveFromCop0Long => {
                    let value = self.read_cop0(op.a, now!());
                    set!(value);
                }
                Kind::MoveToCop0 => self.write_cop0(op.a, b!() as i32 as u64, now!()),
                Kind::MoveToCop0Long => self.write_cop0(op.a, b!(), now!()),
                Kind::Cop0 => {
                    if let Some(target) = self.cop0_operation(op.imm, now!()) {
                        self.way.next = target;
                    }
                }
                Kind::Cache => {
                    let address = (a!() as u32).wrapping_add(op.imm);
                    match self.cpu.translate(address, false) {
                        Ok(physical) => self.caches.operate(op.b, physical),
                        Err(code) => {
                            self.note_bad_address(address, code);
                            fault!(code);
                        }
                    }
                }
                Kind::LoadByte => {
                    let value: u64 = load!(1, read8);
                    set!(value as i8 as u64);
                }
                Kind::LoadByteUnsigned => {
                    let value: u64 = load!(1, read8);
                    set!(value);
                }
                Kind::LoadHalf => {
                    let value: u64 = load!(2, read16);
                    set!(value as i16 as u64);
                }
                Kind::LoadHalfUnsigned => {
                    let value: u64 = load!(2, read16);
                    set!(value);
                }
                Kind::LoadWord => {
                    let value: u64 = load!(4, read32);
                    set32!(value as u32);
                }
                Kind::LoadWordUnsigned => {
                    let value: u64 = load!(4, read32);
                    set!(value);
                }
                Kind::LoadDouble => {
                    let value: u64 = load!(8, read64);
                    set!(value);
                }
                Kind::LoadLinked => {
                    let value: u64 = load!(4, read32);
                    set32!(value as u32);
                    self.link((a!() as u32).wrapping_add(op.imm));
                }
                Kind::LoadLinkedDouble => {
                    let value: u64 = load!(8, read64);
                    set!(value);
                    self.link((a!() as u32).wrapping_add(op.imm));
                }
                Kind::LoadWordLeft
                | Kind::LoadWordRight
                | Kind::LoadDoubleLeft
                | Kind::LoadDoubleRight => {
                    let address = (a!() as u32).wrapping_add(op.imm);
                    match self.load_part(kind, address, b!(), now!()) {
                        Ok(value) => set!(value),
                        Err(code) => {
                            self.note_bad_address(address, code);
                            fault!(code);
                        }
                    }
                }
                Kind::StoreByte => store!(1, write8, u8, b!()),
                Kind::StoreHalf => store!(2, write16, u16, b!()),
                Kind::StoreWord => store!(4, write32, u32, b!()),
                Kind::StoreDouble => store!(8, write64, u64, b!()),
                Kind::StoreWordLeft
                | Kind::StoreWordRight
                | Kind::StoreDoubleLeft
                | Kind::StoreDoubleRight => {
                    let address = (a!() as u32).wrapping_add(op.imm);
                    if let Err(code) = self.store_part(kind, address, b!(), now!()) {
                        self.note_bad_address(address, code);
                        fault!(code);
                    }
                }
                Kind::StoreConditional => {
                    let linked = self.cpu.linked;
                    if linked {
                        store!(4, write32, u32, b!());
                    }
                    set!(linked.into());
                }
                Kind::StoreConditionalDouble => {
                    let linked = self.cpu.linked;
                    if linked {
                        store!(8, write64, u64, b!());
                    }
                    set!(linked.into());
                }
                Kind::LoadFpuWord => {
                    need_fpu!();
                    let value: u64 = load!(4, read32);
                    self.cpu.fpu.write32(op.c, value as u32);
                }
                Kind::LoadFpuDouble => {
                    need_fpu!();
                    let value: u64 = load!(8, read64);
                    self.cpu.fpu.write64(op.c, value);
                }
                Kind::StoreFpuWord => {
                    need_fpu!();
                    store!(4, write32, u32, self.cpu.fpu.read32(op.b).into());
                }
                Kind::StoreFpuDouble => {
                    need_fpu!();
                    store!(8, write64, u64, self.cpu.fpu.read64(op.b));
                }
                Kind::MoveFromFpu => {
                    need_fpu!();
                    set32!(self.cpu.fpu.read32(op.a));
                }
                Kind::MoveFromFpuLong => {
                    need_fpu!();
                    set!(self.cpu.fpu.read64(op.a));
                }
                Kind::MoveToFpu => {
                    need_fpu!();
                    let value = b!() as u32;
                    self.cpu.fpu.write32(op.c, value);
                }
                Kind::MoveToFpuLong => {
                    need_fpu!();
                    let value = b!();
                    self.cpu.fpu.write64(op.c, value);
                }
                Kind::MoveFromFpuControl => {
                    need_fpu!();
                    let value = match op.a {
                        0 => 0xA00,
                        31 => self.cpu.fpu.control(),
                        _ => 0,
                    };
                    set32!(value);
                }
                Kind::MoveToFpuControl => {
                    need_fpu!();
                    let value = b!() as u32;
                    if op.a == 31 && self.cpu.fpu.set_control(value).is_err() {
                        fault!(exception::FPU);
                    }
                }
                Kind::AddS => arithmetic!(quick32, any32, 0),
                Kind::SubS => arithmetic!(quick32, any32, 1),
                Kind::MulS => arithmetic!(quick32, any32, 2),
                Kind::DivS => arithmetic!(quick32, any32, 3),
                Kind::AddD => arithmetic!(quick64, any64, 0),
                Kind::SubD => arithmetic!(quick64, any64, 1),
                Kind::MulD => arithmetic!(quick64, any64, 2),
                Kind::DivD => arithmetic!(quick64, any64, 3),
                Kind::MoveS => {
                    need_fpu!();
                    let value = self.cpu.fpu.read32(op.a);
                    self.cpu.fpu.write32(op.c, value);
                }
                Kind::MoveD => {
                    need_fpu!();
                    let value = self.cpu.fpu.read64(op.a);
                    self.cpu.fpu.write64(op.c, value);
                }
                Kind::Fpu => {
                    need_fpu!();
                    let full = self.code.full_fpu();
                    if self.cpu.fpu.other(op.imm, full).is_err() {
                        fault!(exception::FPU);
                    }
                }
                Kind::Cop2 => {
                    if self.cpu.status() & 1 << 30 == 0 {
                        fault!(exception::COPROCESSOR | 2 << 8);
                    }
                    match op.a {
                        0 | 2 => set32!(self.cpu.cop2 as u32),
                        1 => set!(self.cpu.cop2),
                        4..=6 => self.cpu.cop2 = b!(),
                        _ => fault!(10 | 2 << 8),
                    }
                }
            }
        }
        After::Next
    }

    #[inline(never)]
    fn link(&mut self, address: u32) {
        self.cpu.linked = true;
        if let Ok(physical) = self.cpu.translate(address, false) {
            self.cpu.cop0[crate::cpu::cop0::LINKED_ADDRESS] = (physical >> 4).into();
        }
    }

    /// LWL, LWR, LDL and LDR: loads the part of a value that lies in one aligned place.
    #[inline(never)]
    fn load_part(&mut self, kind: Kind, address: u32, old: u64, now: u64) -> Result<u64, Fault> {
        if matches!(kind, Kind::LoadWordLeft | Kind::LoadWordRight) {
            let word = self.load_slowly(address & !3, 4, now)? as u32;
            let old32 = old as u32;
            return Ok(if kind == Kind::LoadWordLeft {
                let shift = 8 * (address & 3);
                (word << shift | old32 & !(u32::MAX << shift)) as i32 as u64
            } else {
                let shift = 8 * (3 - (address & 3));
                let value = word >> shift | old32 & !(u32::MAX >> shift);
                if shift == 0 {
                    value as i32 as u64
                } else {
                    old & !0xFFFF_FFFF | u64::from(value)
                }
            });
        }
        let double = self.load_slowly(address & !7, 8, now)?;
        Ok(if kind == Kind::LoadDoubleLeft {
            let shift = 8 * (address & 7);
            double << shift | old & !(u64::MAX << shift)
        } else {
            let shift = 8 * (7 - (address & 7));
            double >> shift | old & !(u64::MAX >> shift)
        })
    }

    /// SWL, SWR, SDL and SDR, byte by byte.
    #[inline(never)]
    fn store_part(&mut self, kind: Kind, address: u32, value: u64, now: u64) -> Result<(), Fault> {
        let (size, is_left) = match kind {
            Kind::StoreWordLeft => (4, true),
            Kind::StoreWordRight => (4, false),
            Kind::StoreDoubleLeft => (8, true),
            _ => (8, false),
        };
        let place = address & (size - 1);
        let base = address - place;
        // Which bytes of memory, and how far down in the register the first one is.
        let (bytes, first) = if is_left {
            (place..size, 0)
        } else {
            (0..place + 1, size - 1 - place)
        };
        for (n, byte) in bytes.enumerate() {
            let from = 8 * (size - 1 - first - n as u32);
            self.store_slowly(base + byte, 1, value >> from & 0xFF, now)?;
        }
        Ok(())
    }
}
