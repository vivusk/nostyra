//! Runs decoded instructions.

use crate::console::Console;
use crate::cpu::Cpu;
use crate::op::{address, shift, Kind, Op, LATE_PC};

/// Register `c`, moved as the instruction says.
#[inline(always)]
fn shifted(cpu: &Cpu, op: &Op) -> u32 {
    if op.d & 15 == shift::LEFT {
        cpu.reg(op.c) << (op.imm & 31)
    } else {
        shifted_with_carry(cpu, op).0
    }
}

/// The same, and the carry it leaves.
#[inline(never)]
pub fn shifted_with_carry(cpu: &Cpu, op: &Op) -> (u32, u32) {
    let value = cpu.reg(op.c);
    let carry = cpu.c;
    let by_number = |form, by| shift_by(form, value, by, carry);
    match op.d & 15 {
        shift::ROTATE_CARRY => (value >> 1 | carry << 31, value & 1),
        shift::ROTATED => (op.imm, op.imm >> 31),
        form @ 0..=3 => by_number(form, op.imm),
        form => by_number((form - shift::LEFT_BY) & 3, cpu.reg(op.imm as u8) & 0xFF),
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
fn any_address(cpu: &mut Cpu, op: &Op) -> u32 {
    let offset = if op.d & address::REGISTER == 0 {
        op.imm
    } else {
        let offset = shifted(cpu, op);
        if op.d & address::DOWN != 0 {
            offset.wrapping_neg()
        } else {
            offset
        }
    };
    let base = cpu.reg(op.b);
    let moved = base.wrapping_add(offset);
    if op.d & (address::BEFORE | address::AFTER) != 0 {
        cpu.set_reg(op.b, moved);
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

    /// Runs one processor until its clock reaches `stop_at`, or until it has to wait.
    pub(crate) fn run<const SIDE: usize>(&mut self) {
        let mut clock = self.cores[SIDE].clock;
        let mut at = self.locate::<SIDE>(self.cores[SIDE].pc);

        macro_rules! cpu {
            () => {
                self.cores[SIDE].cpu
            };
        }
        /// Stops here; `$next` is the address to go on at.
        macro_rules! leave {
            ($next:expr) => {{
                let next = $next;
                let core = &mut self.cores[SIDE];
                core.pc = next;
                core.clock = clock;
                return;
            }};
        }

        'next: loop {
            let Some(&op) = self.cores[SIDE].code.ops.get(at) else {
                debug_assert!(false, "outside of any page");
                leave!(self.cores[SIDE].pc)
            };
            at += 1;
            clock += u64::from(op.cost);
            let mut kind = op.kind;

            macro_rules! a {
                () => {
                    cpu!().r[usize::from(op.a & 15)]
                };
            }
            macro_rules! b {
                () => {
                    cpu!().r[usize::from(op.b & 15)]
                };
            }
            macro_rules! c {
                () => {
                    cpu!().r[usize::from(op.c & 15)]
                };
            }
            macro_rules! d {
                () => {
                    cpu!().r[usize::from(op.d & 15)]
                };
            }
            macro_rules! set {
                ($value:expr) => {{
                    let value = $value;
                    a!() = value;
                }};
            }
            /// A result that sets N and Z.
            macro_rules! logic {
                ($value:expr) => {{
                    let value = $value;
                    a!() = value;
                    cpu!().set_nz(value);
                }};
            }
            /// With the carry of the shifter.
            macro_rules! logic_shifted {
                (|$second:ident| $value:expr) => {{
                    let ($second, carry) = shifted_with_carry(&cpu!(), &op);
                    let value = $value;
                    cpu!().c = carry;
                    a!() = value;
                    cpu!().set_nz(value);
                }};
            }
            macro_rules! test {
                ($value:expr) => {{
                    let value = $value;
                    cpu!().set_nz(value);
                }};
            }
            macro_rules! test_shifted {
                (|$second:ident| $value:expr) => {{
                    let ($second, carry) = shifted_with_carry(&cpu!(), &op);
                    let value = $value;
                    cpu!().c = carry;
                    cpu!().set_nz(value);
                }};
            }
            macro_rules! moved {
                () => {
                    shifted(&cpu!(), &op)
                };
            }
            /// `x + y + carry` with flags.
            macro_rules! sum {
                ($x:expr, $y:expr, $carry:expr) => {{
                    let (x, y, carry) = ($x, $y, $carry);
                    cpu!().add(x, y, carry)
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
                            let (bytes, wait) = self.load_slowly::<SIDE, $size>(address, clock);
                            clock += wait;
                            bytes
                        }
                    }
                }};
            }
            macro_rules! store {
                ($address:expr, $bytes:expr) => {{
                    let (address, bytes) = ($address, $bytes);
                    match self.memory.store::<SIDE, _>(address, bytes) {
                        Some(wait) => clock += wait,
                        None => {
                            clock += self.store_slowly::<SIDE, _>(address, bytes, clock);
                            if self.cores[SIDE].waits {
                                leave!(self.cores[SIDE].code.address(at))
                            }
                        }
                    }
                }};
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
                    any_address(&mut cpu!(), &op)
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
                        None => self.locate::<SIDE>(target),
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

            'again: loop {
                use Kind::*;
                match kind {
                    Careful => {
                        if !cpu!().passes(op.cond & 15) {
                            continue 'next;
                        }
                        let core = &mut self.cores[SIDE];
                        let size = if core.cpu.thumb { 2 } else { 4 };
                        let ahead = if op.cond & LATE_PC != 0 {
                            2 * size
                        } else {
                            size
                        };
                        core.cpu.r[15] = core.code.address(at).wrapping_add(ahead);
                        kind = op.inner;
                        continue 'again;
                    }
                    Undecoded => {
                        at -= 1;
                        self.decode_at::<SIDE>(at);
                    }
                    NextPage => {
                        // Also the place to look at events in code without jumps.
                        jump!(self.cores[SIDE].code.address(at - 1))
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
                        cpu!().c = value >> ((32 - op.imm) & 31) & 1;
                        logic!(value << (op.imm & 31))
                    }
                    LsrsNumber => {
                        let value = c!();
                        cpu!().c = value >> ((op.imm - 1) & 31) & 1;
                        logic!(value >> (op.imm & 31))
                    }
                    AsrsNumber => {
                        let value = c!();
                        cpu!().c = value >> ((op.imm - 1) & 31) & 1;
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
                    AdcNumber => set!(b!().wrapping_add(op.imm).wrapping_add(cpu!().c)),
                    AdcShifted => set!(b!().wrapping_add(moved!()).wrapping_add(cpu!().c)),
                    AdcsNumber => set!(sum!(b!(), op.imm, cpu!().c)),
                    AdcsShifted => set!(sum!(b!(), moved!(), cpu!().c)),
                    SbcNumber => set!(b!().wrapping_add(!op.imm).wrapping_add(cpu!().c)),
                    SbcShifted => set!(b!().wrapping_add(!moved!()).wrapping_add(cpu!().c)),
                    SbcsNumber => set!(sum!(b!(), !op.imm, cpu!().c)),
                    SbcsShifted => set!(sum!(b!(), !moved!(), cpu!().c)),
                    RscNumber => set!(op.imm.wrapping_add(!b!()).wrapping_add(cpu!().c)),
                    RscShifted => set!(moved!().wrapping_add(!b!()).wrapping_add(cpu!().c)),
                    RscsNumber => set!(sum!(op.imm, !b!(), cpu!().c)),
                    RscsShifted => set!(sum!(moved!(), !b!(), cpu!().c)),
                    TstNumber => {
                        // A rotated number changes the carry.
                        if op.d == shift::ROTATED {
                            cpu!().c = op.imm >> 31;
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
                        let target = self.calculate_pc::<SIDE>(op.imm);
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
                            cpu!().set_nz_long(result);
                        }
                    }
                    MultiplyHalves => cpu!().multiply_halves(op.imm),
                    Saturate => cpu!().saturate(op.imm),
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
                        let address = any!() & !7;
                        let low = u32::from_le_bytes(load!(4, address));
                        let high = u32::from_le_bytes(load!(4, address | 4));
                        cpu!().set_reg(op.a & 14, low);
                        if op.a & 14 != 14 {
                            cpu!().set_reg(op.a | 1, high);
                        }
                    }
                    StoreDouble => {
                        let values = [cpu!().reg(op.a & 14), cpu!().reg(op.a | 1)];
                        let address = any!() & !7;
                        store!(address, values[0].to_le_bytes());
                        store!(address | 4, values[1].to_le_bytes())
                    }
                    LoadMany => clock += self.load_many::<SIDE>(op.a, op.b, op.imm, clock),
                    LoadManyJump => {
                        clock += self.load_many::<SIDE>(op.a, op.b, op.imm, clock);
                        let target = cpu!().r[15];
                        if op.a & crate::op::block::USER != 0 {
                            self.restore_status::<SIDE>();
                            let thumb = u32::from(cpu!().thumb);
                            jump!(target & !(3 >> thumb))
                        } else if SIDE == 0 {
                            exchange!(target)
                        } else {
                            let thumb = u32::from(cpu!().thumb);
                            jump!(target & !(3 >> thumb))
                        }
                    }
                    StoreMany => {
                        clock += self.store_many::<SIDE>(op.a, op.b, op.imm, clock);
                        if self.cores[SIDE].waits {
                            leave!(self.cores[SIDE].code.address(at))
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
                        if cpu!().passes(op.d) {
                            clock += 2 << SIDE;
                            jump!(op.imm)
                        }
                    }
                    BranchLink => {
                        cpu!().r[14] = return_address!();
                        jump!(op.imm)
                    }
                    BranchLinkExchange => {
                        cpu!().r[14] = return_address!();
                        exchange!(op.imm)
                    }
                    BranchExchange => exchange!(c!()),
                    BranchLinkExchangeRegister => {
                        let target = c!();
                        cpu!().r[14] = return_address!();
                        exchange!(target)
                    }
                    BranchRegister => {
                        let thumb = u32::from(cpu!().thumb);
                        jump!(c!() & !(3 >> thumb))
                    }
                    CallSuffix => {
                        let target = cpu!().r[14].wrapping_add(op.imm);
                        cpu!().r[14] = return_address!();
                        jump!(target & !1)
                    }
                    CallSuffixExchange => {
                        let target = cpu!().r[14].wrapping_add(op.imm);
                        cpu!().r[14] = return_address!();
                        exchange!(target & !3)
                    }
                    SoftwareInterrupt => {
                        let next = self.cores[SIDE].code.address(at);
                        self.cores[SIDE].clock = clock;
                        self.software_interrupt::<SIDE>(op.imm, next);
                        return;
                    }
                    Service => {
                        self.cores[SIDE].clock = clock;
                        self.bios_service::<SIDE>(op.imm);
                        return;
                    }
                    Undefined => {
                        let next = self.cores[SIDE].code.address(at);
                        self.cores[SIDE].clock = clock;
                        self.undefined_instruction::<SIDE>(next);
                        return;
                    }
                    ReadStatus => {
                        let cpu = &mut cpu!();
                        let value = if op.d != 0 { cpu.spsr() } else { cpu.cpsr() };
                        cpu.set_reg(op.a, value);
                    }
                    WriteStatus => {
                        let value = if op.b != 0 { c!() } else { op.imm };
                        self.write_status::<SIDE>(op.a, op.d != 0, value);
                    }
                    Coprocessor => {
                        // Afterwards the memory may lie elsewhere.
                        let next = self.cores[SIDE].code.address(at);
                        if self.coprocessor(op.imm) {
                            leave!(next)
                        }
                    }
                }
                continue 'next;
            }
        }
    }
}
