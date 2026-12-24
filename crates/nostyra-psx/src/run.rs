//! Runs decoded blocks.

use crate::code::code_index;
use crate::console::Console;
use crate::cpu::{
    divide_signed, divide_unsigned, exception, multiply_time, status, Jump, Pending, Place,
    DIVIDE_TIME,
};
use crate::memory::{Byte, Half, Word};
use crate::op::{touches, Kind};

impl Console {
    /// Runs from the current instruction to behind the next jump, or a little less.
    pub(crate) fn run_block(&mut self) {
        let start = self.cpu.pc;
        let Some(at) = code_index(start) else {
            let slot = self.take_slot();
            return self.run_plain(start, 0, 1, slot);
        };
        let mut length = self.code.run(at);
        if length == 0 {
            length = self.decode_block(start, at);
        }
        self.fetch(start, length);
        if self.cpu.pending.register != 0 && !self.settle_pending(start, length) {
            return;
        }
        self.run_ops(start, at, length);
    }

    /// The jump that the next instruction is in the slot of, if a long chain was interrupted.
    pub(crate) fn take_slot(&mut self) -> Option<Jump> {
        std::mem::take(&mut self.cpu.in_slot).then_some(Jump {
            next: self.cpu.slot_next,
            taken: true,
        })
    }

    /// Finishes a load that the last block left behind. False if the slow way had to run the
    /// block, because its first instruction can tell the difference.
    fn settle_pending(&mut self, start: u32, length: u32) -> bool {
        let Pending { register, value } = self.cpu.pending;
        let slot = self.take_slot();
        if slot.is_some() {
            self.run_plain(start, 0, 1, slot);
            return false;
        }
        if self.is_plain || touches(self.opcode_at(start), register) {
            self.run_plain(start, 0, length, None);
            return false;
        }
        self.cpu.pending = Pending::default();
        self.cpu.r[usize::from(register & 63)] = value;
        true
    }

    fn run_ops(&mut self, start: u32, at: usize, length: u32) {
        if self.is_plain {
            return self.run_plain(start, 0, length, None);
        }
        let mut next = start.wrapping_add(length * 4);
        // The instruction in the slot of a jump. Memory does not tell: it may have changed.
        let mut slot = u32::MAX;

        for i in 0..length {
            let op = self.code.op(at + i as usize);
            // The time of this instruction.
            macro_rules! now {
                () => {
                    self.clock + u64::from(i)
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
                    let value = $value;
                    self.cpu.r[usize::from(op.c & 63)] = value;
                }};
            }
            macro_rules! branch {
                ($condition:expr) => {{
                    slot = i + 1;
                    if $condition {
                        next = start.wrapping_add(i * 4).wrapping_add(op.imm);
                    }
                }};
            }
            macro_rules! link {
                () => {
                    set!(start.wrapping_add(i * 4 + 8))
                };
            }
            macro_rules! fault {
                ($code:expr) => {
                    return self.fault($code, start, i, (slot == i).then_some(next))
                };
            }
            macro_rules! load {
                ($size:ty) => {{
                    let address = a!().wrapping_add(op.imm);
                    match self.load::<$size>(address, now!()) {
                        Ok(value) => value,
                        Err(code) => fault!(code),
                    }
                }};
            }
            macro_rules! store {
                ($size:ty, $value:expr) => {{
                    let address = a!().wrapping_add(op.imm);
                    let value = $value;
                    if let Err(code) = self.store::<$size>(address, value, now!()) {
                        fault!(code);
                    }
                }};
            }
            macro_rules! need_cop0 {
                () => {
                    if let Err(code) = self.check_coprocessor(0, false) {
                        fault!(code);
                    }
                };
            }
            macro_rules! need_gte {
                () => {
                    if self.cpu.status() & status::GTE == 0 {
                        fault!(exception::COPROCESSOR | 2 << 28);
                    }
                    self.wait_for_gte(i);
                };
            }

            match op.kind {
                Kind::Undecoded | Kind::Careful => {
                    let jump = (slot == i).then(|| jump_before(start, i, next));
                    return self.run_plain(start, i, length, jump);
                }
                Kind::Nop => {}
                Kind::Set => set!(op.imm),
                Kind::AddImm => set!(a!().wrapping_add(op.imm)),
                Kind::AddImmTrap => match (a!() as i32).checked_add(op.imm as i32) {
                    Some(sum) => set!(sum as u32),
                    None => fault!(exception::OVERFLOW),
                },
                Kind::SltImm => set!(((a!() as i32) < op.imm as i32).into()),
                Kind::SltuImm => set!((a!() < op.imm).into()),
                Kind::AndImm => set!(a!() & op.imm),
                Kind::OrImm => set!(a!() | op.imm),
                Kind::XorImm => set!(a!() ^ op.imm),
                Kind::Add => set!(a!().wrapping_add(b!())),
                Kind::AddTrap => match (a!() as i32).checked_add(b!() as i32) {
                    Some(sum) => set!(sum as u32),
                    None => fault!(exception::OVERFLOW),
                },
                Kind::Sub => set!(a!().wrapping_sub(b!())),
                Kind::SubTrap => match (a!() as i32).checked_sub(b!() as i32) {
                    Some(difference) => set!(difference as u32),
                    None => fault!(exception::OVERFLOW),
                },
                Kind::And => set!(a!() & b!()),
                Kind::Or => set!(a!() | b!()),
                Kind::Xor => set!(a!() ^ b!()),
                Kind::Nor => set!(!(a!() | b!())),
                Kind::Slt => set!(((a!() as i32) < b!() as i32).into()),
                Kind::Sltu => set!((a!() < b!()).into()),
                Kind::ShiftLeft => set!(b!() << (op.imm & 31)),
                Kind::ShiftRight => set!(b!() >> (op.imm & 31)),
                Kind::ShiftRightSigned => set!((b!() as i32 >> (op.imm & 31)) as u32),
                Kind::ShiftLeftBy => set!(b!() << (a!() & 31)),
                Kind::ShiftRightBy => set!(b!() >> (a!() & 31)),
                Kind::ShiftRightSignedBy => set!((b!() as i32 >> (a!() & 31)) as u32),
                Kind::Mult => self.multiply(a!(), b!(), true, now!()),
                Kind::Multu => self.multiply(a!(), b!(), false, now!()),
                Kind::Div => self.divide(a!(), b!(), true, now!()),
                Kind::Divu => self.divide(a!(), b!(), false, now!()),
                Kind::MoveFromHi => {
                    self.wait_for_hi_lo(i);
                    set!(self.cpu.hi);
                }
                Kind::MoveFromLo => {
                    self.wait_for_hi_lo(i);
                    set!(self.cpu.lo);
                }
                Kind::MoveToHi => self.cpu.hi = a!(),
                Kind::MoveToLo => self.cpu.lo = a!(),
                Kind::Jump => {
                    slot = i + 1;
                    next = start.wrapping_add(i * 4 + 4) & 0xF000_0000 | op.imm;
                }
                Kind::JumpLink => {
                    slot = i + 1;
                    next = start.wrapping_add(i * 4 + 4) & 0xF000_0000 | op.imm;
                    link!();
                }
                Kind::JumpRegister => {
                    slot = i + 1;
                    next = a!();
                }
                Kind::JumpRegisterLink => {
                    slot = i + 1;
                    next = a!();
                    link!();
                }
                Kind::BranchEqual => branch!(a!() == b!()),
                Kind::BranchNotEqual => branch!(a!() != b!()),
                Kind::BranchNotPositive => branch!(a!() as i32 <= 0),
                Kind::BranchPositive => branch!(a!() as i32 > 0),
                Kind::BranchNegative => branch!((a!() as i32) < 0),
                Kind::BranchNotNegative => branch!(a!() as i32 >= 0),
                Kind::BranchNegativeLink => {
                    branch!((a!() as i32) < 0);
                    link!();
                }
                Kind::BranchNotNegativeLink => {
                    branch!(a!() as i32 >= 0);
                    link!();
                }
                Kind::Raise => fault!(op.a.into()),
                Kind::MoveFromCop0 => {
                    need_cop0!();
                    set!(self.cpu.read_cop0(op.a));
                }
                Kind::MoveToCop0 => {
                    need_cop0!();
                    self.write_cop0(op.a, b!());
                }
                Kind::ReturnFromException => {
                    need_cop0!();
                    self.cpu.pop_status();
                    self.next_event = 0;
                }
                Kind::MoveFromGte => {
                    need_gte!();
                    set!(self.gte.read(op.a));
                }
                Kind::MoveToGte => {
                    need_gte!();
                    self.gte.write(op.a, b!());
                }
                Kind::GteCommand => {
                    need_gte!();
                    let time = self.gte.run(op.imm);
                    self.cpu.gte_ready = now!() + time;
                }
                Kind::LoadByte => set!(load!(Byte) as i8 as u32),
                Kind::LoadByteUnsigned => set!(load!(Byte)),
                Kind::LoadHalf => set!(load!(Half) as i16 as u32),
                Kind::LoadHalfUnsigned => set!(load!(Half)),
                Kind::LoadWord => set!(load!(Word)),
                Kind::LoadWordLeft => {
                    let address = a!().wrapping_add(op.imm);
                    match self.load::<Word>(address & !3, now!()) {
                        Ok(value) => set!(merge_left(b!(), value, address)),
                        Err(code) => fault!(code),
                    }
                }
                Kind::LoadWordRight => {
                    let address = a!().wrapping_add(op.imm);
                    match self.load::<Word>(address & !3, now!()) {
                        Ok(value) => set!(merge_right(b!(), value, address)),
                        Err(code) => fault!(code),
                    }
                }
                Kind::StoreByte => store!(Byte, b!()),
                Kind::StoreHalf => store!(Half, b!()),
                Kind::StoreWord => store!(Word, b!()),
                Kind::StoreWordLeft => {
                    if let Err(code) = self.store_left(a!().wrapping_add(op.imm), b!(), now!()) {
                        fault!(code);
                    }
                }
                Kind::StoreWordRight => {
                    if let Err(code) = self.store_right(a!().wrapping_add(op.imm), b!(), now!()) {
                        fault!(code);
                    }
                }
                Kind::LoadGte => {
                    need_gte!();
                    let value = load!(Word);
                    self.gte.write(op.b, value);
                }
                Kind::StoreGte => {
                    need_gte!();
                    store!(Word, self.gte.read(op.b));
                }
                Kind::SlotLoad => {
                    if i == 0 {
                        // Reached by a jump of its own, so this is no slot.
                        return self.run_plain(start, i, length, None);
                    }
                    let value = match op.b {
                        0x20 => load!(Byte) as i8 as u32,
                        0x21 => load!(Half) as i16 as u32,
                        0x23 => load!(Word),
                        0x24 => load!(Byte),
                        _ => load!(Half),
                    };
                    self.cpu.pending = Pending {
                        register: op.c,
                        value,
                    };
                }
                Kind::Bios => {
                    self.clock += u64::from(i) + 1;
                    return self.bios_call(op.imm, start.wrapping_add(i * 4));
                }
            }
        }
        self.clock += u64::from(length);
        self.cpu.pc = next;
    }

    #[cold]
    fn fault(&mut self, code: u32, start: u32, i: u32, next: Option<u32>) {
        let jump = next.map(|next| jump_before(start, i, next));
        let pc = start.wrapping_add(i * 4);
        self.clock += u64::from(i) + 1;
        self.raise(code, Place { pc, jump });
        self.next_event = 0;
    }

    pub(crate) fn write_cop0(&mut self, register: u8, value: u32) {
        self.cpu.write_cop0(register, value);
        self.memory.set_isolation(self.cpu.status());
        self.next_event = 0;
    }

    pub(crate) fn multiply(&mut self, a: u32, b: u32, signed: bool, now: u64) {
        let product = if signed {
            (i64::from(a as i32) * i64::from(b as i32)) as u64
        } else {
            u64::from(a) * u64::from(b)
        };
        self.cpu.hi = (product >> 32) as u32;
        self.cpu.lo = product as u32;
        self.cpu.hi_lo_ready = now + multiply_time(a, signed);
    }

    pub(crate) fn divide(&mut self, a: u32, b: u32, signed: bool, now: u64) {
        (self.cpu.lo, self.cpu.hi) = if signed {
            divide_signed(a, b)
        } else {
            divide_unsigned(a, b)
        };
        self.cpu.hi_lo_ready = now + DIVIDE_TIME;
    }

    /// Waits until the result of a multiplication or division is there. `i` is how far the
    /// instruction is behind `self.clock`.
    #[inline(always)]
    pub(crate) fn wait_for_hi_lo(&mut self, i: u32) {
        let now = self.clock + u64::from(i);
        self.clock += self.cpu.hi_lo_ready.saturating_sub(now);
    }

    #[inline(always)]
    pub(crate) fn wait_for_gte(&mut self, i: u32) {
        let now = self.clock + u64::from(i);
        self.clock += self.cpu.gte_ready.saturating_sub(now);
    }

    /// SWL: the upper bytes of the register, up to and including the one at `address`.
    pub(crate) fn store_left(&mut self, address: u32, value: u32, now: u64) -> Result<(), u32> {
        let word = address & !3;
        match address & 3 {
            0 => self.store::<Byte>(word, value >> 24, now),
            1 => self.store::<Half>(word, value >> 16, now),
            2 => {
                self.store::<Half>(word, value >> 8, now)?;
                self.store::<Byte>(word + 2, value >> 24, now)
            }
            _ => self.store::<Word>(word, value, now),
        }
    }

    /// SWR: the lower bytes of the register, from the one at `address` on.
    pub(crate) fn store_right(&mut self, address: u32, value: u32, now: u64) -> Result<(), u32> {
        match address & 3 {
            0 => self.store::<Word>(address, value, now),
            1 => {
                self.store::<Byte>(address, value, now)?;
                self.store::<Half>(address + 1, value >> 8, now)
            }
            2 => self.store::<Half>(address, value, now),
            _ => self.store::<Byte>(address, value, now),
        }
    }
}

/// The jump to `next` that has instruction `i` of a block in its slot.
fn jump_before(start: u32, i: u32, next: u32) -> Jump {
    Jump {
        next,
        taken: next != start.wrapping_add(i * 4 + 4),
    }
}

/// LWL: the bytes up to `address` go to the upper end of the register.
pub(crate) fn merge_left(old: u32, word: u32, address: u32) -> u32 {
    let shift = 24 - 8 * (address & 3);
    old & !(u32::MAX << shift) | word << shift
}

/// LWR: the bytes from `address` on go to the lower end of the register.
pub(crate) fn merge_right(old: u32, word: u32, address: u32) -> u32 {
    let shift = 8 * (address & 3);
    old & !(u32::MAX >> shift) | word >> shift
}
