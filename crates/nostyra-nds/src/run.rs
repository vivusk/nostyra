//! Runs decoded instructions.

use crate::console::Console;
use crate::cpu::Flags;
use crate::op::{address, shift, Kind, Op, LATE_PC};

/// Register `c`, moved as the instruction says.
#[inline(always)]
fn shifted(r: &[u32; 16], carry: u32, op: &Op) -> u32 {
    if op.d & 15 == shift::LEFT {
        r[usize::from(op.c & 15)] << (op.imm & 31)
    } else {
        shifted_with_carry(r, carry, op).0
    }
}

/// The same, and the carry it leaves.
#[inline(always)]
pub fn shifted_with_carry(r: &[u32; 16], carry: u32, op: &Op) -> (u32, u32) {
    let by = if op.d & 15 >= shift::LEFT_BY && op.d & 15 != shift::ROTATED {
        r[op.imm as usize & 15] & 0xFF
    } else {
        op.imm
    };
    any_shift(op.d & 15, r[usize::from(op.c & 15)], by, carry)
}

/// Takes no `Op`: a reference to it would force the main loop to keep it in memory.
#[inline(never)]
fn any_shift(form: u8, value: u32, by: u32, carry: u32) -> (u32, u32) {
    match form {
        shift::ROTATE_CARRY => (value >> 1 | carry << 31, value & 1),
        shift::ROTATED => (by, by >> 31),
        form @ 0..=3 => shift_by(form, value, by, carry),
        form => shift_by((form - shift::LEFT_BY) & 3, value, by, carry),
    }
}

/// Shifts by any number of bits; by 0 changes nothing.
fn shift_by(form: u8, value: u32, by: u32, carry: u32) -> (u32, u32) {
    if by == 0 {
        return (value, carry);
    }
    let over = by.min(33);
    match form {
        shift::LEFT => {
            let wide = u64::from(value) << over;
            (wide as u32, (wide >> 32) as u32 & 1)
        }
        shift::RIGHT => {
            let wide = u64::from(value) << 1 >> over;
            ((wide >> 1) as u32, wide as u32 & 1)
        }
        shift::SIGNED_RIGHT => {
            let wide = i64::from(value as i32) << 1 >> over;
            ((wide >> 1) as u32, wide as u32 & 1)
        }
        _ => {
            let value = value.rotate_right(by & 31);
            (value, value >> 31)
        }
    }
}

/// The address of an `Any` transfer; changes the base.
#[inline(always)]
fn any_address(r: &mut [u32; 16], carry: u32, op: &Op) -> u32 {
    let offset = if op.d & address::REGISTER == 0 {
        op.imm
    } else {
        let offset = shifted(r, carry, op);
        if op.d & address::DOWN != 0 {
            offset.wrapping_neg()
        } else {
            offset
        }
    };
    let base = r[usize::from(op.b & 15)];
    let moved = base.wrapping_add(offset);
    if op.d & (address::BEFORE | address::AFTER) != 0 {
        r[usize::from(op.b & 15)] = moved;
    }
    if op.d & address::AFTER != 0 {
        base
    } else {
        moved
    }
}

impl Console {
    /// The place of an address among the decoded instructions.
    #[inline(never)]
    fn locate<const SIDE: usize>(&mut self, address: u32) -> usize {
        let place = self.memory.place(SIDE, address);
        let core = &mut self.cores[SIDE];
        core.code.locate(address, place, core.cpu.thumb)
    }

    /// STRD, and STR and STRB of register 15. They are rare, so they stay out of the way of the
    /// others. The first word may move away the page that is being run: where to go on has to be
    /// written down before.
    #[inline(never)]
    fn store_rarely<const SIDE: usize>(&mut self, kind: Kind, address: u32, values: [u32; 2]) {
        let [first, second] = values.map(u32::to_le_bytes);
        let now = self.cores[SIDE].clock;
        let wait = match kind {
            Kind::StorePcByteAny => self.store_any::<SIDE, 1>(address, [first[0]], now),
            Kind::StorePcAny => self.store_any::<SIDE, 4>(address, first, now),
            _ => {
                let address = address & !3;
                let wait = self.store_any::<SIDE, 4>(address, first, now);
                self.cores[SIDE].clock += wait;
                let now = self.cores[SIDE].clock;
                self.store_any::<SIDE, 4>(address.wrapping_add(4), second, now)
            }
        };
        self.cores[SIDE].clock += wait;
    }

    /// Runs one processor until its clock reaches `stop_at`, or until it has to wait.
    pub(crate) fn run<const SIDE: usize>(&mut self) {
        let mut clock = self.cores[SIDE].clock;
        let core = &self.cores[SIDE];
        let mut at = match core.code.resume(core.pc, core.cpu.thumb) {
            Some(at) => at,
            None => self.locate::<SIDE>(core.pc),
        };

        // Copies of what every instruction needs, which can stay in the computer's
        // registers. `sync` and `reload` go around everything that uses the originals.
        let mut r: [u32; 16] = self.cores[SIDE].cpu.r;
        let mut flags: Flags = self.cores[SIDE].cpu.flags;
        let mut ops: Vec<Op> = std::mem::take(&mut self.cores[SIDE].code.ops);
        macro_rules! sync {
            () => {{
                let core = &mut self.cores[SIDE];
                core.cpu.r = r;
                core.cpu.flags = flags;
                core.clock = clock;
                std::mem::swap(&mut core.code.ops, &mut ops);
            }};
        }
        macro_rules! reload {
            () => {{
                let core = &mut self.cores[SIDE];
                r = core.cpu.r;
                flags = core.cpu.flags;
                std::mem::swap(&mut core.code.ops, &mut ops);
            }};
        }
        /// For what only needs the decoded instructions.
        macro_rules! with_ops {
            ($work:expr) => {{
                std::mem::swap(&mut self.cores[SIDE].code.ops, &mut ops);
                let result = $work;
                std::mem::swap(&mut self.cores[SIDE].code.ops, &mut ops);
                result
            }};
        }
        /// Stops here; `$next` is the address to go on at.
        macro_rules! leave {
            ($next:expr) => {{
                let next = $next;
                sync!();
                self.cores[SIDE].pc = next;
                return;
            }};
        }

        'next: loop {
            // A reference: each instruction then reads only the fields it needs.
            let Some(op) = ops.get(at) else {
                debug_assert!(false, "outside of any page");
                leave!(self.cores[SIDE].pc)
            };
            at = (at | 1) + 1;
            clock += u64::from(op.cost);

            macro_rules! a {
                () => {
                    r[usize::from(op.a & 15)]
                };
            }
            macro_rules! b {
                () => {
                    r[usize::from(op.b & 15)]
                };
            }
            macro_rules! c {
                () => {
                    r[usize::from(op.c & 15)]
                };
            }
            macro_rules! d {
                () => {
                    r[usize::from(op.d & 15)]
                };
            }
            /// Finds the register first: a load may change the decoded instructions.
            macro_rules! set {
                ($value:expr) => {{
                    let register = usize::from(op.a & 15);
                    let value = $value;
                    r[register] = value;
                }};
            }
            /// A result that sets N and Z.
            macro_rules! logic {
                ($value:expr) => {{
                    let value = $value;
                    a!() = value;
                    flags.set_nz(value);
                }};
            }
            /// With the carry of the shifter.
            macro_rules! logic_shifted {
                (|$second:ident| $value:expr) => {{
                    let ($second, carry) = shifted_with_carry(&r, flags.c, op);
                    let value = $value;
                    flags.c = carry;
                    a!() = value;
                    flags.set_nz(value);
                }};
            }
            macro_rules! test {
                ($value:expr) => {{
                    let value = $value;
                    flags.set_nz(value);
                }};
            }
            macro_rules! test_shifted {
                (|$second:ident| $value:expr) => {{
                    let ($second, carry) = shifted_with_carry(&r, flags.c, op);
                    let value = $value;
                    flags.c = carry;
                    flags.set_nz(value);
                }};
            }
            macro_rules! moved {
                () => {
                    shifted(&r, flags.c, op)
                };
            }
            /// `x + y + carry` with flags.
            macro_rules! sum {
                ($x:expr, $y:expr, $carry:expr) => {{
                    let (x, y, carry) = ($x, $y, $carry);
                    flags.add(x, y, carry)
                }};
            }
            macro_rules! load {
                ($size:literal, $address:expr) => {{
                    let address = $address;
                    match self.memory.load::<SIDE, $size>(address) {
                        Some((bytes, wait)) => {
                            clock += wait;
                            bytes
                        }
                        None => {
                            // Reading a register of the sound can write to memory.
                            let (bytes, wait) =
                                with_ops!(self.load_slowly::<SIDE, $size>(address, clock));
                            clock += wait;
                            bytes
                        }
                    }
                }};
            }
            /// Writes. True if the processor may have something else to do now.
            macro_rules! put {
                ($address:expr, $bytes:expr) => {{
                    let (address, bytes) = ($address, $bytes);
                    match self.memory.store::<SIDE, _>(address, bytes) {
                        Some(wait) => {
                            clock += wait;
                            false
                        }
                        None => {
                            // Chips for saved games are told apart by who writes to them.
                            self.cores[SIDE].pc = self.cores[SIDE].code.address(at);
                            // A transfer that starts here stops the processor for a while.
                            self.cores[SIDE].clock = clock;
                            let wait =
                                with_ops!(self.store_slowly::<SIDE, _>(address, bytes, clock));
                            clock = self.cores[SIDE].clock + wait;
                            true
                        }
                    }
                }};
            }
            /// Leaves after an instruction that wrote, if there is a reason.
            macro_rules! written {
                ($asks:expr) => {{
                    if $asks && self.cores[SIDE].must_leave() {
                        leave!(self.cores[SIDE].pc)
                    }
                }};
            }
            macro_rules! store {
                ($address:expr, $bytes:expr) => {
                    written!(put!($address, $bytes))
                };
            }
            macro_rules! word {
                ($address:expr) => {{
                    let address = $address;
                    u32::from_le_bytes(load!(4, address)).rotate_right(8 * (address & 3))
                }};
            }
            macro_rules! half {
                ($address:expr) => {{
                    let address = $address;
                    let value = u32::from(u16::from_le_bytes(load!(2, address)));
                    if SIDE == 0 {
                        value
                    } else {
                        value.rotate_right(8 * (address & 1))
                    }
                }};
            }
            macro_rules! signed_half {
                ($address:expr) => {{
                    let address = $address;
                    let value = i16::from_le_bytes(load!(2, address));
                    if SIDE == 1 && address & 1 != 0 {
                        (value >> 8) as u32
                    } else {
                        value as u32
                    }
                }};
            }
            macro_rules! byte {
                ($address:expr) => {{
                    let [value] = load!(1, $address);
                    value
                }};
            }
            macro_rules! any {
                () => {
                    any_address(&mut r, flags.c, op)
                };
            }
            macro_rules! jump {
                ($target:expr) => {{
                    let target = $target;
                    if clock >= self.cores[SIDE].stop_at {
                        leave!(target)
                    }
                    at = match self.cores[SIDE].code.local(target) {
                        Some(at) => at,
                        None => with_ops!(self.locate::<SIDE>(target)),
                    };
                    continue 'next;
                }};
            }
            /// Bit 0 of the address chooses ARM or Thumb.
            macro_rules! exchange {
                ($target:expr) => {{
                    let target = $target;
                    let thumb = target & 1 != 0;
                    let core = &mut self.cores[SIDE];
                    if core.cpu.thumb != thumb {
                        core.cpu.thumb = thumb;
                        core.code.leave_page();
                    }
                    jump!(target & if thumb { !1 } else { !3 })
                }};
            }
            /// The address after this instruction, as calls keep it.
            macro_rules! return_address {
                () => {{
                    let core = &self.cores[SIDE];
                    core.code.address(at) | u32::from(core.cpu.thumb)
                }};
            }

            {
                use Kind::*;
                match op.kind {
                    Careful => {
                        if !flags.passes(op.cond & 15) {
                            continue 'next;
                        }
                        let core = &self.cores[SIDE];
                        let size = if core.cpu.thumb { 2 } else { 4 };
                        let ahead = if op.cond & LATE_PC != 0 {
                            2 * size
                        } else {
                            size
                        };
                        r[15] = core.code.address(at).wrapping_add(ahead);
                        // The instruction itself waits next to this one.
                        at -= 1;
                    }
                    Undecoded => {
                        at -= 2;
                        with_ops!(self.decode_at::<SIDE>(at));
                    }
                    NextPage => {
                        // Also the place to look at events in code without jumps.
                        jump!(self.cores[SIDE].code.address(at - 2))
                    }
                    Nop => {}

                    AndNumber => set!(b!() & op.imm),
                    AndRegister => set!(b!() & c!()),
                    AndShifted => set!(b!() & moved!()),
                    AndsNumber => logic!(b!() & op.imm),
                    AndsRegister => logic!(b!() & c!()),
                    AndsShifted => logic_shifted!(|second| b!() & second),
                    EorNumber => set!(b!() ^ op.imm),
                    EorRegister => set!(b!() ^ c!()),
                    EorShifted => set!(b!() ^ moved!()),
                    EorsNumber => logic!(b!() ^ op.imm),
                    EorsRegister => logic!(b!() ^ c!()),
                    EorsShifted => logic_shifted!(|second| b!() ^ second),
                    OrrNumber => set!(b!() | op.imm),
                    OrrRegister => set!(b!() | c!()),
                    OrrShifted => set!(b!() | moved!()),
                    OrrsNumber => logic!(b!() | op.imm),
                    OrrsRegister => logic!(b!() | c!()),
                    OrrsShifted => logic_shifted!(|second| b!() | second),
                    BicNumber => set!(b!() & !op.imm),
                    BicRegister => set!(b!() & !c!()),
                    BicShifted => set!(b!() & !moved!()),
                    BicsNumber => logic!(b!() & !op.imm),
                    BicsRegister => logic!(b!() & !c!()),
                    BicsShifted => logic_shifted!(|second| b!() & !second),
                    MovNumber => set!(op.imm),
                    MovRegister => set!(c!()),
                    MovShifted => set!(moved!()),
                    MovsNumber => logic!(op.imm),
                    MovsRegister => logic!(c!()),
                    MovsShifted => logic_shifted!(|second| second),
                    MvnRegister => set!(!c!()),
                    MvnShifted => set!(!moved!()),
                    MvnsNumber => logic!(!op.imm),
                    MvnsRegister => logic!(!c!()),
                    MvnsShifted => logic_shifted!(|second| !second),
                    LslNumber => set!(c!() << (op.imm & 31)),
                    LslsNumber => {
                        let value = c!();
                        flags.c = value >> ((32 - op.imm) & 31) & 1;
                        logic!(value << (op.imm & 31))
                    }
                    LsrsNumber => {
                        let value = c!();
                        flags.c = value >> ((op.imm - 1) & 31) & 1;
                        logic!(value >> (op.imm & 31))
                    }
                    AsrsNumber => {
                        let value = c!();
                        flags.c = value >> ((op.imm - 1) & 31) & 1;
                        logic!((value as i32 >> (op.imm & 31)) as u32)
                    }

                    SubNumber => set!(b!().wrapping_sub(op.imm)),
                    SubRegister => set!(b!().wrapping_sub(c!())),
                    SubShifted => set!(b!().wrapping_sub(moved!())),
                    SubsNumber => set!(sum!(b!(), !op.imm, 1)),
                    SubsRegister => set!(sum!(b!(), !c!(), 1)),
                    SubsShifted => set!(sum!(b!(), !moved!(), 1)),
                    RsbNumber => set!(op.imm.wrapping_sub(b!())),
                    RsbShifted => set!(moved!().wrapping_sub(b!())),
                    RsbsNumber => set!(sum!(op.imm, !b!(), 1)),
                    RsbsShifted => set!(sum!(moved!(), !b!(), 1)),
                    AddNumber => set!(b!().wrapping_add(op.imm)),
                    AddRegister => set!(b!().wrapping_add(c!())),
                    AddShifted => set!(b!().wrapping_add(moved!())),
                    AddsNumber => set!(sum!(b!(), op.imm, 0)),
                    AddsRegister => set!(sum!(b!(), c!(), 0)),
                    AddsShifted => set!(sum!(b!(), moved!(), 0)),
                    AdcNumber => set!(b!().wrapping_add(op.imm).wrapping_add(flags.c)),
                    AdcShifted => set!(b!().wrapping_add(moved!()).wrapping_add(flags.c)),
                    AdcsNumber => set!(sum!(b!(), op.imm, flags.c)),
                    AdcsShifted => set!(sum!(b!(), moved!(), flags.c)),
                    SbcNumber => set!(b!().wrapping_add(!op.imm).wrapping_add(flags.c)),
                    SbcShifted => set!(b!().wrapping_add(!moved!()).wrapping_add(flags.c)),
                    SbcsNumber => set!(sum!(b!(), !op.imm, flags.c)),
                    SbcsShifted => set!(sum!(b!(), !moved!(), flags.c)),
                    RscNumber => set!(op.imm.wrapping_add(!b!()).wrapping_add(flags.c)),
                    RscShifted => set!(moved!().wrapping_add(!b!()).wrapping_add(flags.c)),
                    RscsNumber => set!(sum!(op.imm, !b!(), flags.c)),
                    RscsShifted => set!(sum!(moved!(), !b!(), flags.c)),
                    TstNumber => {
                        // A rotated number changes the carry.
                        if op.d == shift::ROTATED {
                            flags.c = op.imm >> 31;
                        }
                        test!(b!() & op.imm)
                    }
                    TstRegister => test!(b!() & c!()),
                    TstShifted => test_shifted!(|second| b!() & second),
                    TeqNumber => test!(b!() ^ op.imm),
                    TeqShifted => test_shifted!(|second| b!() ^ second),
                    CmpNumber => {
                        sum!(b!(), !op.imm, 1);
                    }
                    CmpRegister => {
                        sum!(b!(), !c!(), 1);
                    }
                    CmpShifted => {
                        sum!(b!(), !moved!(), 1);
                    }
                    CmnNumber => {
                        sum!(b!(), op.imm, 0);
                    }
                    CmnShifted => {
                        sum!(b!(), moved!(), 0);
                    }
                    CalculatePc => {
                        let op = *op;
                        sync!();
                        let target = self.calculate_pc::<SIDE>(op.imm);
                        reload!();
                        jump!(target)
                    }

                    Multiply => {
                        let added = if op.d & 16 != 0 { 0 } else { d!() };
                        set!(b!().wrapping_mul(c!()).wrapping_add(added))
                    }
                    Multiplys => {
                        let added = if op.d & 16 != 0 { 0 } else { d!() };
                        logic!(b!().wrapping_mul(c!()).wrapping_add(added))
                    }
                    MultiplyLong => {
                        let (x, y) = (b!(), c!());
                        let mut result = if op.imm & 2 != 0 {
                            (i64::from(x as i32) * i64::from(y as i32)) as u64
                        } else {
                            u64::from(x) * u64::from(y)
                        };
                        if op.imm & 1 != 0 {
                            let old = u64::from(a!()) << 32 | u64::from(d!());
                            result = result.wrapping_add(old);
                        }
                        d!() = result as u32;
                        a!() = (result >> 32) as u32;
                        if op.imm & 4 != 0 {
                            flags.set_nz_long(result);
                        }
                    }
                    MultiplyHalves => {
                        let op = *op;
                        sync!();
                        self.cores[SIDE].cpu.multiply_halves(op.imm);
                        reload!()
                    }
                    Saturate => {
                        let op = *op;
                        sync!();
                        self.cores[SIDE].cpu.saturate(op.imm);
                        reload!()
                    }
                    CountZeros => set!(c!().leading_zeros()),

                    LoadWord => set!(word!(b!().wrapping_add(op.imm))),
                    LoadWordIndexed => set!(word!(b!().wrapping_add(c!()))),
                    LoadWordAny => set!(word!(any!())),
                    LoadWordAt => set!(word!(op.imm)),
                    LoadWordPc => {
                        let target = word!(any!());
                        if SIDE == 0 {
                            exchange!(target)
                        } else {
                            jump!(target & !3)
                        }
                    }
                    LoadHalf => set!(half!(b!().wrapping_add(op.imm))),
                    LoadHalfIndexed => set!(half!(b!().wrapping_add(c!()))),
                    LoadHalfAny => set!(half!(any!())),
                    LoadByte => set!(byte!(b!().wrapping_add(op.imm)).into()),
                    LoadByteIndexed => set!(byte!(b!().wrapping_add(c!())).into()),
                    LoadByteAny => set!(byte!(any!()).into()),
                    LoadSignedHalf => set!(signed_half!(b!().wrapping_add(op.imm))),
                    LoadSignedHalfAny => set!(signed_half!(any!())),
                    LoadSignedByte => set!(byte!(b!().wrapping_add(op.imm)) as i8 as u32),
                    LoadSignedByteAny => set!(byte!(any!()) as i8 as u32),
                    StoreWord => store!(b!().wrapping_add(op.imm), a!().to_le_bytes()),
                    StoreWordIndexed => store!(b!().wrapping_add(c!()), a!().to_le_bytes()),
                    StoreWordAny => {
                        let value = a!();
                        store!(any!(), value.to_le_bytes())
                    }
                    StoreHalf => store!(b!().wrapping_add(op.imm), (a!() as u16).to_le_bytes()),
                    StoreHalfIndexed => {
                        store!(b!().wrapping_add(c!()), (a!() as u16).to_le_bytes())
                    }
                    StoreHalfAny => {
                        let value = a!() as u16;
                        store!(any!(), value.to_le_bytes())
                    }
                    StoreByte => store!(b!().wrapping_add(op.imm), [a!() as u8]),
                    StoreByteIndexed => store!(b!().wrapping_add(c!()), [a!() as u8]),
                    StoreByteAny => {
                        let value = a!() as u8;
                        store!(any!(), [value])
                    }
                    LoadDouble => {
                        let first = usize::from(op.a & 14);
                        let address = any!() & !3;
                        let low = u32::from_le_bytes(load!(4, address));
                        let high = u32::from_le_bytes(load!(4, address.wrapping_add(4)));
                        r[first] = low;
                        if first != 14 {
                            r[first + 1] = high;
                        }
                    }
                    StoreDouble | StorePcAny | StorePcByteAny => {
                        let kind = op.kind;
                        let mut values = [r[15]; 2];
                        if kind == StoreDouble {
                            let first = usize::from(op.a & 14);
                            values = [r[first], r[first + 1]];
                        } else {
                            // The value is late, but not the address.
                            r[15] = r[15].wrapping_sub(4);
                        }
                        let address = any!();
                        let core = &mut self.cores[SIDE];
                        (core.pc, core.clock) = (core.code.address(at), clock);
                        with_ops!(self.store_rarely::<SIDE>(kind, address, values));
                        clock = self.cores[SIDE].clock;
                        written!(true)
                    }
                    LoadMany => {
                        let op = *op;
                        sync!();
                        clock += self.load_many::<SIDE>(op.a, op.b, op.imm, clock);
                        reload!()
                    }
                    LoadManyJump => {
                        let op = *op;
                        sync!();
                        clock += self.load_many::<SIDE>(op.a, op.b, op.imm, clock);
                        if op.a & crate::op::block::USER != 0 {
                            let target = self.cores[SIDE].cpu.r[15];
                            self.restore_status::<SIDE>();
                            reload!();
                            let thumb = u32::from(self.cores[SIDE].cpu.thumb);
                            jump!(target & !(3 >> thumb))
                        }
                        reload!();
                        let target = r[15];
                        if SIDE == 0 {
                            exchange!(target)
                        } else {
                            let thumb = u32::from(self.cores[SIDE].cpu.thumb);
                            jump!(target & !(3 >> thumb))
                        }
                    }
                    StoreMany => {
                        let op = *op;
                        self.cores[SIDE].pc = self.cores[SIDE].code.address(at);
                        sync!();
                        let time = self.store_many::<SIDE>(op.a, op.b, op.imm);
                        clock = self.cores[SIDE].clock + time;
                        reload!();
                        if self.cores[SIDE].must_leave() {
                            leave!(self.cores[SIDE].pc)
                        }
                    }
                    Swap => {
                        let (address, value) = (b!(), c!());
                        set!(word!(address));
                        store!(address, value.to_le_bytes())
                    }
                    SwapByte => {
                        let (address, value) = (b!(), c!() as u8);
                        set!(byte!(address).into());
                        store!(address, [value])
                    }

                    Branch => jump!(op.imm),
                    BranchIf => {
                        if flags.passes(op.d) {
                            clock += 2 << SIDE;
                            jump!(op.imm)
                        }
                    }
                    BranchLink => {
                        r[14] = return_address!();
                        jump!(op.imm)
                    }
                    BranchLinkExchange => {
                        r[14] = return_address!();
                        exchange!(op.imm)
                    }
                    BranchExchange => exchange!(c!()),
                    BranchLinkExchangeRegister => {
                        let target = c!();
                        r[14] = return_address!();
                        exchange!(target)
                    }
                    BranchRegister => {
                        let thumb = u32::from(self.cores[SIDE].cpu.thumb);
                        jump!(c!() & !(3 >> thumb))
                    }
                    CallSuffix => {
                        let target = r[14].wrapping_add(op.imm);
                        r[14] = return_address!();
                        jump!(target & !1)
                    }
                    CallSuffixExchange => {
                        let target = r[14].wrapping_add(op.imm);
                        r[14] = return_address!();
                        exchange!(target & !3)
                    }
                    SoftwareInterrupt => {
                        let next = self.cores[SIDE].code.address(at);
                        let op = *op;
                        sync!();
                        self.software_interrupt::<SIDE>(op.imm, next);
                        return;
                    }
                    Service => {
                        let op = *op;
                        sync!();
                        self.bios_service::<SIDE>(op.imm);
                        return;
                    }
                    Undefined => {
                        let next = self.cores[SIDE].code.address(at);
                        sync!();
                        self.undefined_instruction::<SIDE>(next);
                        return;
                    }
                    ReadStatus => {
                        let op = *op;
                        sync!();
                        let cpu = &mut self.cores[SIDE].cpu;
                        let value = if op.d != 0 { cpu.spsr() } else { cpu.cpsr() };
                        cpu.set_reg(op.a, value);
                        reload!()
                    }
                    WriteStatus => {
                        let value = if op.b != 0 { c!() } else { op.imm };
                        let op = *op;
                        sync!();
                        self.write_status::<SIDE>(op.a, op.d != 0, value);
                        reload!();
                        if self.cores[SIDE].must_leave() {
                            leave!(self.cores[SIDE].code.address(at))
                        }
                    }
                    Coprocessor => {
                        // Afterwards the memory may lie elsewhere.
                        let next = self.cores[SIDE].code.address(at);
                        let op = *op;
                        sync!();
                        let leaves = self.coprocessor(op.imm);
                        reload!();
                        if leaves {
                            leave!(next)
                        }
                    }
                }
            }
        }
    }
}
