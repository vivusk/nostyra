//! The plain interpreter: one instruction at a time, straight from memory.
//!
//! It runs the cases that decoded blocks leave out, such as an instruction that still sees
//! the old value of a register behind a load, or a jump in the slot of a jump. Told to run
//! everything, it is what tests compare the short ways with.

use crate::code::code_index;
use crate::console::Console;
use crate::cpu::{cop0, exception, status, Jump, Pending, Place, NOWHERE};
use crate::memory::{Byte, Half, Word};
use crate::op::{ends_block, field, merges_load, touches};
use crate::run::{merge_left, merge_right};

/// A chain of jumps in the slots of jumps is interrupted after this many.
const LONGEST_CHAIN: u32 = 64;

/// What an instruction did besides changing memory and the machine.
struct Done {
    /// The register it wrote, or [`NOWHERE`].
    written: u8,
    jump: Option<Jump>,
}

impl Done {
    const NOTHING: Self = Self {
        written: NOWHERE,
        jump: None,
    };
}

impl Console {
    /// Runs a block from its instruction `first` on. Behind it, `length` counts. `slot` is
    /// the jump that the first instruction is in the slot of.
    pub(crate) fn run_plain(
        &mut self,
        start: u32,
        first: u32,
        length: u32,
        mut slot: Option<Jump>,
    ) {
        let mut pc = start.wrapping_add(first * 4);
        let mut count = first;
        loop {
            // An address without code raises an exception instead.
            if count >= length && code_index(pc).is_some() {
                self.fetch(pc, 1);
            }
            let now = self.clock + u64::from(count);
            let load = std::mem::take(&mut self.cpu.pending);
            let opcode = self.fetch_opcode(pc, now);
            let has_bios = code_index(pc).is_some_and(|at| self.has_built_in_bios(at));
            if let (Ok(opcode), true) = (opcode, has_bios) {
                if opcode >> 26 == 0x3F {
                    self.cpu.r[usize::from(load.register & 63)] = load.value;
                    self.clock += u64::from(count) + 1;
                    return self.bios_call(opcode & 0xFFFF, pc);
                }
            }
            let result = opcode.and_then(|opcode| self.step_plain(opcode, pc, count, load));
            let written = result.as_ref().map_or(NOWHERE, |done| done.written);
            count += 1;
            if load.register != 0
                && load.register != written
                && (load.register != self.cpu.pending.register
                    || result.is_err()
                    || opcode.is_ok_and(merges_load))
            {
                self.cpu.r[usize::from(load.register & 63)] = load.value;
            }
            self.cpu.r[0] = 0;
            let done = match result {
                Ok(done) => done,
                Err(code) => {
                    self.clock += u64::from(count);
                    self.next_event = 0;
                    return self.raise(code, Place { pc, jump: slot });
                }
            };

            let next = slot.map_or(pc.wrapping_add(4), |jump| jump.next);
            if let Some(jump) = done.jump {
                if count >= LONGEST_CHAIN {
                    self.cpu.in_slot = true;
                    self.cpu.slot_next = jump.next;
                    if self.cpu.pending.register == 0 {
                        self.cpu.pending.register = NOWHERE;
                    }
                    self.clock += u64::from(count);
                    self.cpu.pc = next;
                    return;
                }
            } else if slot.is_some() || count >= length || opcode.is_ok_and(ends_block) {
                if slot.is_none() {
                    self.settle_early(next);
                }
                self.clock += u64::from(count);
                self.cpu.pc = next;
                return;
            }
            slot = done.jump.map(|jump| Jump {
                next: jump.next,
                taken: jump.next != next.wrapping_add(4),
            });
            pc = next;
        }
    }

    /// Decoded blocks finish a load at once if the instruction behind it cannot tell. Do the
    /// same here, so that both leave the same state.
    fn settle_early(&mut self, next: u32) {
        let Pending { register, value } = self.cpu.pending;
        if register != 0 && code_index(next).is_some() && !touches(self.opcode_at(next), register) {
            self.cpu.r[usize::from(register & 63)] = value;
            self.cpu.pending = Pending::default();
        }
    }

    fn fetch_opcode(&mut self, pc: u32, now: u64) -> Result<u32, u32> {
        if code_index(pc).is_some() {
            return Ok(self.opcode_at(pc));
        }
        if pc & 3 != 0 {
            self.cpu.cop0[cop0::BAD_ADDRESS] = pc;
            return Err(exception::ADDRESS_LOAD);
        }
        // Programs can run in the registers of some devices.
        match pc & 0x1FFF_FFFF {
            0x1F80_1080..=0x1F80_10FF | 0x1F80_1C00..=0x1F80_1FFF
                if matches!(pc >> 29, 0 | 4 | 5) =>
            {
                self.load::<Word>(pc, now)
            }
            _ => Err(exception::BUS_FETCH),
        }
    }

    fn step_plain(&mut self, opcode: u32, pc: u32, count: u32, load: Pending) -> Result<Done, u32> {
        let (rs, rt, rd) = (field::rs(opcode), field::rt(opcode), field::rd(opcode));
        let s = self.cpu.r[usize::from(rs)];
        let t = self.cpu.r[usize::from(rt)];
        let imm = field::signed(opcode);
        let address = s.wrapping_add(imm);
        let link = pc.wrapping_add(8);

        macro_rules! now {
            () => {
                self.clock + u64::from(count)
            };
        }
        let trap = |sum: Option<i32>| sum.map(|sum| sum as u32).ok_or(exception::OVERFLOW);
        let to = |next: u32| {
            Ok(Done {
                written: NOWHERE,
                jump: Some(Jump { next, taken: true }),
            })
        };
        let branch = |condition: bool| {
            let way = if condition {
                field::branch_offset(opcode)
            } else {
                8
            };
            to(pc.wrapping_add(way))
        };

        let (register, value) = match opcode >> 26 {
            0 => {
                let shift = opcode >> 6 & 31;
                let value = match opcode & 63 {
                    0 => t << shift,
                    2 => t >> shift,
                    3 => (t as i32 >> shift) as u32,
                    4 => t << (s & 31),
                    6 => t >> (s & 31),
                    7 => (t as i32 >> (s & 31)) as u32,
                    8 => return to(s),
                    9 => {
                        let mut done = to(s)?;
                        done.written = rd;
                        self.cpu.r[usize::from(rd)] = link;
                        return Ok(done);
                    }
                    12 => return Err(exception::SYSCALL),
                    13 => return Err(exception::BREAKPOINT),
                    16 => {
                        self.wait_for_hi_lo(count);
                        self.cpu.hi
                    }
                    18 => {
                        self.wait_for_hi_lo(count);
                        self.cpu.lo
                    }
                    17 => {
                        self.cpu.hi = s;
                        return Ok(Done::NOTHING);
                    }
                    19 => {
                        self.cpu.lo = s;
                        return Ok(Done::NOTHING);
                    }
                    24 | 25 => {
                        self.multiply(s, t, opcode & 1 == 0, now!());
                        return Ok(Done::NOTHING);
                    }
                    26 | 27 => {
                        self.divide(s, t, opcode & 1 == 0, now!());
                        return Ok(Done::NOTHING);
                    }
                    32 => trap((s as i32).checked_add(t as i32))?,
                    33 => s.wrapping_add(t),
                    34 => trap((s as i32).checked_sub(t as i32))?,
                    35 => s.wrapping_sub(t),
                    36 => s & t,
                    37 => s | t,
                    38 => s ^ t,
                    39 => !(s | t),
                    42 => ((s as i32) < t as i32).into(),
                    43 => (s < t).into(),
                    _ => return Err(exception::RESERVED),
                };
                (rd, value)
            }
            1 => {
                let negative = (s as i32) < 0;
                let mut done = branch(negative == (rt & 1 == 0))?;
                if rt & 0x1E == 0x10 {
                    done.written = 31;
                    self.cpu.r[31] = link;
                }
                return Ok(done);
            }
            2 | 3 => {
                let mut done = to(pc.wrapping_add(4) & 0xF000_0000 | field::jump_target(opcode))?;
                if opcode >> 26 == 3 {
                    done.written = 31;
                    self.cpu.r[31] = link;
                }
                return Ok(done);
            }
            4 => return branch(s == t),
            5 => return branch(s != t),
            6 => return branch(s as i32 <= 0),
            7 => return branch(s as i32 > 0),
            8 => (rt, trap((s as i32).checked_add(imm as i32))?),
            9 => (rt, s.wrapping_add(imm)),
            10 => (rt, ((s as i32) < imm as i32).into()),
            11 => (rt, (s < imm).into()),
            12 => (rt, s & opcode & 0xFFFF),
            13 => (rt, s | opcode & 0xFFFF),
            14 => (rt, s ^ opcode & 0xFFFF),
            15 => (rt, opcode << 16),
            0x10..=0x13 => {
                let (value, jump) = self.step_coprocessor(opcode, pc, t, count)?;
                if let Some(value) = value {
                    self.cpu.pending = Pending::new(rt, value);
                }
                return Ok(Done {
                    written: NOWHERE,
                    jump,
                });
            }
            0x20..=0x26 => {
                let old = if load.register == rt { load.value } else { t };
                let value = match opcode >> 26 {
                    0x20 => self.load::<Byte>(address, now!())? as i8 as u32,
                    0x21 => self.load::<Half>(address, now!())? as i16 as u32,
                    0x22 => {
                        let word = self.load::<Word>(address & !3, now!())?;
                        merge_left(old, word, address)
                    }
                    0x23 => self.load::<Word>(address, now!())?,
                    0x24 => self.load::<Byte>(address, now!())?,
                    0x25 => self.load::<Half>(address, now!())?,
                    _ => {
                        let word = self.load::<Word>(address & !3, now!())?;
                        merge_right(old, word, address)
                    }
                };
                if rt != 0 {
                    self.cpu.pending = Pending::new(rt, value);
                }
                return Ok(Done::NOTHING);
            }
            0x28 => {
                return self
                    .store::<Byte>(address, t, now!())
                    .map(|()| Done::NOTHING)
            }
            0x29 => {
                return self
                    .store::<Half>(address, t, now!())
                    .map(|()| Done::NOTHING)
            }
            0x2A => return self.store_left(address, t, now!()).map(|()| Done::NOTHING),
            0x2B => {
                return self
                    .store::<Word>(address, t, now!())
                    .map(|()| Done::NOTHING)
            }
            0x2E => return self.store_right(address, t, now!()).map(|()| Done::NOTHING),
            0x30..=0x33 => {
                self.check_coprocessor(opcode >> 26 & 3, true)?;
                if opcode >> 26 == 0x32 {
                    self.wait_for_gte(count);
                }
                let value = self.load::<Word>(address, now!())?;
                if opcode >> 26 == 0x32 {
                    self.gte.write(rt, value);
                }
                return Ok(Done::NOTHING);
            }
            0x38..=0x3B => {
                self.check_coprocessor(opcode >> 26 & 3, true)?;
                let value = if opcode >> 26 == 0x3A {
                    self.wait_for_gte(count);
                    self.gte.read(rt)
                } else {
                    0
                };
                self.store::<Word>(address, value, now!())?;
                return Ok(Done::NOTHING);
            }
            _ => return Err(exception::RESERVED),
        };
        self.cpu.r[usize::from(register)] = value;
        Ok(Done {
            written: register,
            jump: None,
        })
    }

    /// `for_memory`: loads and stores need coprocessor 0 to be switched on even where its
    /// other instructions do not.
    pub(crate) fn check_coprocessor(&self, number: u32, for_memory: bool) -> Result<(), u32> {
        let is_kernel = self.cpu.status() & 2 == 0;
        if self.cpu.status() >> (28 + number) & 1 != 0 || number == 0 && is_kernel && !for_memory {
            Ok(())
        } else {
            Err(exception::COPROCESSOR | number << 28)
        }
    }

    /// Returns what goes to a register, and a jump.
    fn step_coprocessor(
        &mut self,
        opcode: u32,
        pc: u32,
        t: u32,
        count: u32,
    ) -> Result<(Option<u32>, Option<Jump>), u32> {
        let number = opcode >> 26 & 3;
        let rd = field::rd(opcode);
        let operation = opcode >> 21 & 31;
        self.check_coprocessor(number, false)?;
        if number == 2 {
            debug_assert!(self.cpu.status() & status::GTE != 0);
            self.wait_for_gte(count);
        }
        match (number, operation) {
            (0, 0) => return Ok((Some(self.cpu.read_cop0(rd)), None)),
            (0, 4) => self.write_cop0(rd, t),
            (0, 16..) => match opcode & 63 {
                16 => {
                    self.cpu.pop_status();
                    self.next_event = 0;
                }
                1 | 2 | 6 | 8 => return Err(exception::RESERVED),
                _ => {}
            },
            (0, _) => return Err(exception::COPROCESSOR),
            (2, 0) => return Ok((Some(self.gte.read(rd)), None)),
            (2, 2) => return Ok((Some(self.gte.read(rd + 32)), None)),
            (2, 4) => self.gte.write(rd, t),
            (2, 6) => self.gte.write(rd + 32, t),
            (2, 16..) => {
                let time = self.gte.run(opcode);
                self.cpu.gte_ready = self.clock + u64::from(count) + time;
            }
            // The condition of a coprocessor is never true.
            (_, 8) => {
                let way = if field::rt(opcode) & 1 == 0 {
                    field::branch_offset(opcode)
                } else {
                    8
                };
                let next = pc.wrapping_add(way);
                return Ok((None, Some(Jump { next, taken: true })));
            }
            (1 | 3, 0 | 2) => return Ok((Some(0), None)),
            _ => {}
        }
        Ok((None, None))
    }
}
