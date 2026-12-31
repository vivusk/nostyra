//! What each instruction does that is no jump. Used by the main loop, and for slots.

use crate::bus::Bus;
use crate::code::PIECE;
use crate::cpu::{exception, fpscr, sr, Cpu};
use crate::decode::control;
use crate::fpu;
use crate::memory::{Memory, RAM};
use crate::op::{kind as k, Op};

/// Where plain memory is, whatever the upper bits say about caches: address bits 26 to 28.
/// (It also covers a few addresses above 0xE0000000 where nothing is and nobody looks.)
pub const PLACE: u32 = 0x1C00_0000;
pub const MAIN: u32 = 0x0C00_0000;

/// Whether an address is in main memory, for a program that reaches it with loads and stores.
pub fn is_main(address: u32) -> bool {
    (address ^ MAIN) & PLACE == 0
}

/// The registers of a number of 64 bits.
#[inline(always)]
fn pair(f: &[u32; 32], n: usize) -> [u32; 2] {
    [f[n & 14], f[n & 14 | 1]]
}

#[inline(always)]
fn set_pair(f: &mut [u32; 32], n: usize, value: [u32; 2]) {
    [f[n & 14], f[n & 14 | 1]] = value;
}

/// The first register of a pair that is moved: odd numbers mean the other bank.
#[inline(always)]
fn moved_pair(n: usize) -> usize {
    n & 14 | (n & 1) << 4
}

/// What the main loop has to do after an instruction. With the first two of the other cases,
/// `bus.now` is the time.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum After {
    Nothing,
    /// Decoded code has changed: the time of the run is wrong. This is our own business, so
    /// nothing else may happen here, not even an event that is due.
    NewCode,
    /// Something outside of main memory was used: there may be an event or an exception.
    Look,
    /// It is a jump or something else for the main loop, or no instruction at all. Nothing
    /// has been done.
    NotPlain,
    /// The quick way does not know this case. Nothing has been done that would matter if the
    /// instruction runs again from the start.
    Rare,
}

/// Runs an instruction. `now` is the time behind it. With `QUICK` it leaves alone what is rare
/// and needs functions of its own.
#[inline(always)]
pub fn run<const QUICK: bool>(
    op: Op,
    at: usize,
    cpu: &mut Cpu,
    t: &mut u32,
    // Not as a value: a copy for every instruction would keep compilers from joining this
    // `match` with the one of the main loop.
    memory: &mut Memory<'_>,
    bus: &mut Bus,
    now: impl Fn(&Memory<'_>) -> u64,
) -> After {
    let mut after = After::Nothing;
    macro_rules! n {
        () => {
            cpu.r[op.n()]
        };
    }
    macro_rules! m {
        () => {
            cpu.r[op.m()]
        };
    }
    macro_rules! load {
        ($kind:ty, $address:expr) => {{
            const SIZE: usize = std::mem::size_of::<$kind>();
            let address: u32 = $address;
            if (address ^ MAIN) & (PLACE | (SIZE as u32 - 1)) == 0 {
                let place = address as usize & (RAM - SIZE);
                let mut bytes = [0; SIZE];
                bytes.copy_from_slice(&memory.ram[place..place + SIZE]);
                <$kind>::from_le_bytes(bytes)
            } else if QUICK {
                return After::Rare;
            } else {
                bus.now = now(memory);
                let value = load_elsewhere(cpu, memory.again(), bus, address, SIZE as u32);
                if bus.wants_attention() {
                    after = After::Look;
                }
                value as $kind
            }
        }};
    }
    macro_rules! store {
        ($kind:ty, $address:expr, $value:expr) => {{
            const SIZE: usize = std::mem::size_of::<$kind>();
            let address: u32 = $address;
            let value: $kind = $value;
            if (address ^ MAIN) & (PLACE | (SIZE as u32 - 1)) == 0 {
                let place = address as usize & (RAM - SIZE);
                if QUICK && memory.marks[place / PIECE] != 0 {
                    return After::Rare;
                }
                memory.ram[place..place + SIZE].copy_from_slice(&value.to_le_bytes());
                if !QUICK && memory.marks[place / PIECE] != 0 {
                    // The first half of a pair may have taken away what tells the time.
                    if after == After::Nothing {
                        bus.now = now(memory);
                    }
                    if memory.forget(place, SIZE) {
                        after = after.max(After::NewCode);
                    }
                }
            } else if QUICK {
                if !is_queue(address, SIZE as u32) {
                    return After::Rare;
                }
                bus.now = now(memory);
                cpu.queues[address as usize >> 2 & 15] = value.into();
                if bus.wants_attention() {
                    after = after.max(After::Look);
                }
            } else {
                if after == After::Nothing {
                    bus.now = now(memory);
                }
                store_elsewhere(cpu, memory.again(), bus, address, SIZE as u32, value.into());
                if bus.wants_attention() {
                    after = After::Look;
                }
            }
        }};
    }
    macro_rules! flag {
        ($condition:expr) => {
            *t = u32::from($condition)
        };
    }
    macro_rules! change_byte {
        ($value:ident => $new:expr) => {{
            let address = cpu.gbr.wrapping_add(cpu.r[0]);
            let $value = load!(u8, address);
            store!(u8, address, $new);
        }};
    }
    macro_rules! calculate {
        ($single:path, $double:ident) => {{
            let (n, m) = (op.n(), op.m());
            if cpu.fpscr & fpscr::DOUBLE == 0 {
                cpu.f[n] = $single(cpu.f[n], cpu.f[m], cpu.fpscr);
            } else if QUICK {
                return After::Rare;
            } else {
                double(cpu, fpu::Double::$double, n, m);
            }
        }};
    }
    macro_rules! load_float {
        ($address:expr) => {{
            let address: u32 = $address;
            if cpu.fpscr & fpscr::PAIRS == 0 {
                cpu.f[op.n()] = load!(u32, address);
            } else {
                let first = moved_pair(op.n());
                cpu.f[first] = load!(u32, address);
                cpu.f[first + 1] = load!(u32, address.wrapping_add(4));
            }
        }};
    }
    macro_rules! store_float {
        ($address:expr) => {{
            let address: u32 = $address;
            if cpu.fpscr & fpscr::PAIRS == 0 {
                store!(u32, address, cpu.f[op.m()]);
            } else {
                let first = moved_pair(op.m());
                store!(u32, address, cpu.f[first]);
                store!(u32, address.wrapping_add(4), cpu.f[first + 1]);
            }
        }};
    }
    /// How far the address of a floating-point move goes on.
    macro_rules! float_step {
        () => {
            4 << (cpu.fpscr >> 20 & 1)
        };
    }
    // The address of the instruction, plus 4. The upper bits do not matter: code is always in
    // main memory.
    macro_rules! pc {
        () => {
            (at as u32 * 2).wrapping_add(4)
        };
    }
    match op.kind() {
        k::Nop | k::Ocb => {}
        k::MovImm => n!() = op.signed(),
        k::Mov => n!() = m!(),
        k::MovT => n!() = *t,
        k::MovA => {
            let base = cpu.pc & 0xFF00_0000 | pc!() & 0xFF_FFFC;
            cpu.r[0] = base.wrapping_add(op.number());
        }
        k::SwapB => {
            let value = m!();
            n!() = value & 0xFFFF_0000 | (value & 0xFF) << 8 | value >> 8 & 0xFF;
        }
        k::SwapW => n!() = m!().rotate_left(16),
        k::Xtrct => n!() = m!() << 16 | n!() >> 16,
        k::LoadPcW => {
            let place = (pc!() + op.number()) as usize & (RAM - 2);
            n!() = i16::from_le_bytes([memory.ram[place], memory.ram[place + 1]]) as u32;
        }
        k::LoadPcL => n!() = memory.read32((pc!() & !3) + op.number()),

        k::LoadB => n!() = load!(u8, m!()) as i8 as u32,
        k::LoadW => n!() = load!(u16, m!()) as i16 as u32,
        k::LoadL => n!() = load!(u32, m!()),
        k::LoadIncB => {
            let address = m!();
            let value = load!(u8, address) as i8 as u32;
            m!() = address.wrapping_add(1);
            n!() = value;
        }
        k::LoadIncW => {
            let address = m!();
            let value = load!(u16, address) as i16 as u32;
            m!() = address.wrapping_add(2);
            n!() = value;
        }
        k::LoadIncL => {
            let address = m!();
            let value = load!(u32, address);
            m!() = address.wrapping_add(4);
            n!() = value;
        }
        k::LoadAtB => cpu.r[0] = load!(u8, m!().wrapping_add(op.number())) as i8 as u32,
        k::LoadAtW => cpu.r[0] = load!(u16, m!().wrapping_add(op.number())) as i16 as u32,
        k::LoadAtL => n!() = load!(u32, m!().wrapping_add(op.number())),
        k::LoadIndexB => n!() = load!(u8, m!().wrapping_add(cpu.r[0])) as i8 as u32,
        k::LoadIndexW => n!() = load!(u16, m!().wrapping_add(cpu.r[0])) as i16 as u32,
        k::LoadIndexL => n!() = load!(u32, m!().wrapping_add(cpu.r[0])),
        k::LoadGbrB => cpu.r[0] = load!(u8, cpu.gbr.wrapping_add(op.number())) as i8 as u32,
        k::LoadGbrW => cpu.r[0] = load!(u16, cpu.gbr.wrapping_add(op.number())) as i16 as u32,
        k::LoadGbrL => cpu.r[0] = load!(u32, cpu.gbr.wrapping_add(op.number())),

        k::StoreB => store!(u8, n!(), m!() as u8),
        k::StoreW => store!(u16, n!(), m!() as u16),
        k::StoreL => store!(u32, n!(), m!()),
        k::StoreDecB => {
            let (address, value) = (n!().wrapping_sub(1), m!());
            store!(u8, address, value as u8);
            n!() = address;
        }
        k::StoreDecW => {
            let (address, value) = (n!().wrapping_sub(2), m!());
            store!(u16, address, value as u16);
            n!() = address;
        }
        k::StoreDecL => {
            let (address, value) = (n!().wrapping_sub(4), m!());
            store!(u32, address, value);
            n!() = address;
        }
        k::StoreAtB => store!(u8, m!().wrapping_add(op.number()), cpu.r[0] as u8),
        k::StoreAtW => store!(u16, m!().wrapping_add(op.number()), cpu.r[0] as u16),
        k::StoreAtL => store!(u32, n!().wrapping_add(op.number()), m!()),
        k::StoreIndexB => store!(u8, n!().wrapping_add(cpu.r[0]), m!() as u8),
        k::StoreIndexW => store!(u16, n!().wrapping_add(cpu.r[0]), m!() as u16),
        k::StoreIndexL => store!(u32, n!().wrapping_add(cpu.r[0]), m!()),
        k::StoreGbrB => store!(u8, cpu.gbr.wrapping_add(op.number()), cpu.r[0] as u8),
        k::StoreGbrW => store!(u16, cpu.gbr.wrapping_add(op.number()), cpu.r[0] as u16),
        k::StoreGbrL => store!(u32, cpu.gbr.wrapping_add(op.number()), cpu.r[0]),

        k::Add => n!() = n!().wrapping_add(m!()),
        k::AddImm => n!() = n!().wrapping_add(op.signed()),
        k::AddC => {
            let (sum, first) = n!().overflowing_add(m!());
            let (sum, second) = sum.overflowing_add(*t);
            n!() = sum;
            flag!(first | second);
        }
        k::AddV => {
            let (sum, overflow) = (n!() as i32).overflowing_add(m!() as i32);
            n!() = sum as u32;
            flag!(overflow);
        }
        k::Sub => n!() = n!().wrapping_sub(m!()),
        k::SubC => {
            let (rest, first) = n!().overflowing_sub(m!());
            let (rest, second) = rest.overflowing_sub(*t);
            n!() = rest;
            flag!(first | second);
        }
        k::SubV => {
            let (rest, overflow) = (n!() as i32).overflowing_sub(m!() as i32);
            n!() = rest as u32;
            flag!(overflow);
        }
        k::Neg => n!() = m!().wrapping_neg(),
        k::NegC => {
            let value = m!();
            n!() = 0_u32.wrapping_sub(value).wrapping_sub(*t);
            flag!(value | *t != 0);
        }
        k::CmpEqImm => flag!(cpu.r[0] == op.signed()),
        k::CmpEq => flag!(n!() == m!()),
        k::CmpHs => flag!(n!() >= m!()),
        k::CmpGe => flag!(n!() as i32 >= m!() as i32),
        k::CmpHi => flag!(n!() > m!()),
        k::CmpGt => flag!(n!() as i32 > m!() as i32),
        k::CmpPz => flag!(n!() as i32 >= 0),
        k::CmpPl => flag!(n!() as i32 > 0),
        k::CmpStr => {
            let differs = n!() ^ m!();
            flag!(differs.to_le_bytes().contains(&0));
        }
        k::Div0S => {
            let (q, m) = (n!() >> 31, m!() >> 31);
            cpu.sr = cpu.sr & !(sr::Q | sr::M) | q << 8 | m << 9;
            *t = q ^ m;
        }
        k::Div0U => {
            cpu.sr &= !(sr::Q | sr::M);
            *t = 0;
        }
        k::Div1 => *t = cpu.divide_step(op.n(), op.m(), *t),
        k::Dt => {
            let value = n!().wrapping_sub(1);
            n!() = value;
            flag!(value == 0);
        }
        k::MulL => cpu.macl = n!().wrapping_mul(m!()),
        k::MulsW => cpu.macl = (i32::from(n!() as i16) * i32::from(m!() as i16)) as u32,
        k::MuluW => cpu.macl = u32::from(n!() as u16) * u32::from(m!() as u16),
        k::DmulsL => {
            let product = i64::from(n!() as i32) * i64::from(m!() as i32);
            (cpu.mach, cpu.macl) = ((product >> 32) as u32, product as u32);
        }
        k::DmuluL => {
            let product = u64::from(n!()) * u64::from(m!());
            (cpu.mach, cpu.macl) = ((product >> 32) as u32, product as u32);
        }
        k::MacL => {
            let address = n!();
            let a = load!(u32, address);
            // With only one register, the second number lies behind the first one.
            let other = if op.n() == op.m() {
                address.wrapping_add(4)
            } else {
                m!()
            };
            let b = load!(u32, other);
            n!() = address.wrapping_add(4);
            m!() = other.wrapping_add(4);
            cpu.multiply_add_long(a, b);
        }
        k::MacW => {
            let address = n!();
            let a = load!(u16, address);
            // With only one register, the second number lies behind the first one.
            let other = if op.n() == op.m() {
                address.wrapping_add(2)
            } else {
                m!()
            };
            let b = load!(u16, other);
            n!() = address.wrapping_add(2);
            m!() = other.wrapping_add(2);
            cpu.multiply_add_word(a, b);
        }
        k::ExtsB => n!() = m!() as i8 as u32,
        k::ExtsW => n!() = m!() as i16 as u32,
        k::ExtuB => n!() = m!() & 0xFF,
        k::ExtuW => n!() = m!() & 0xFFFF,
        k::And => n!() &= m!(),
        k::AndImm => cpu.r[0] &= op.number(),
        k::Or => n!() |= m!(),
        k::OrImm => cpu.r[0] |= op.number(),
        k::Xor => n!() ^= m!(),
        k::XorImm => cpu.r[0] ^= op.number(),
        k::Not => n!() = !m!(),
        k::Tst => flag!(n!() & m!() == 0),
        k::TstImm => flag!(cpu.r[0] & op.number() == 0),
        k::AndB => change_byte!(value => value & op.number() as u8),
        k::OrB => change_byte!(value => value | op.number() as u8),
        k::XorB => change_byte!(value => value ^ op.number() as u8),
        k::TstB => {
            let value = load!(u8, cpu.gbr.wrapping_add(cpu.r[0]));
            flag!(value & op.number() as u8 == 0);
        }
        k::TasB => {
            let address = n!();
            let value = load!(u8, address);
            flag!(value == 0);
            store!(u8, address, value | 0x80);
        }
        k::Rotl => {
            n!() = n!().rotate_left(1);
            *t = n!() & 1;
        }
        k::Rotr => {
            *t = n!() & 1;
            n!() = n!().rotate_right(1);
        }
        k::Rotcl => {
            let value = n!();
            n!() = value << 1 | *t;
            *t = value >> 31;
        }
        k::Rotcr => {
            let value = n!();
            n!() = value >> 1 | *t << 31;
            *t = value & 1;
        }
        k::Shad => {
            let by = m!();
            let value = n!() as i32;
            n!() = if by as i32 >= 0 {
                value << (by & 31)
            } else if by & 31 == 0 {
                value >> 31
            } else {
                value >> (32 - (by & 31))
            } as u32;
        }
        k::Shld => {
            let by = m!();
            let value = n!();
            n!() = if by as i32 >= 0 {
                value << (by & 31)
            } else if by & 31 == 0 {
                0
            } else {
                value >> (32 - (by & 31))
            };
        }
        k::Shll => {
            *t = n!() >> 31;
            n!() <<= 1;
        }
        k::Shlr => {
            *t = n!() & 1;
            n!() >>= 1;
        }
        k::Shar => {
            *t = n!() & 1;
            n!() = (n!() as i32 >> 1) as u32;
        }
        k::Shll2 => n!() <<= 2,
        k::Shlr2 => n!() >>= 2,
        k::Shll8 => n!() <<= 8,
        k::Shlr8 => n!() >>= 8,
        k::Shll16 => n!() <<= 16,
        k::Shlr16 => n!() >>= 16,

        k::ClrMac => (cpu.mach, cpu.macl) = (0, 0),
        k::ClrS => cpu.sr &= !sr::S,
        k::SetS => cpu.sr |= sr::S,
        k::ClrT => *t = 0,
        k::SetT => *t = 1,
        k::MovCa => store!(u32, n!(), cpu.r[0]),
        k::Pref => {
            let address = n!();
            if address >> 26 == 0xE0 >> 2 {
                if QUICK {
                    return After::Rare;
                }
                bus.now = now(memory);
                bus.send_queue(memory.again(), &cpu.queues, address);
                if bus.wants_attention() {
                    after = After::Look;
                }
            }
        }
        k::StsMach => n!() = cpu.mach,
        k::StsMacl => n!() = cpu.macl,
        k::StsPr => n!() = cpu.pr,
        k::StsFpul => n!() = cpu.fpul,
        k::StsFpscr => n!() = cpu.fpscr,
        k::StsDecMach | k::StsDecMacl | k::StsDecPr | k::StsDecFpul | k::StsDecFpscr => {
            let value = match op.kind() {
                k::StsDecMach => cpu.mach,
                k::StsDecMacl => cpu.macl,
                k::StsDecPr => cpu.pr,
                k::StsDecFpul => cpu.fpul,
                _ => cpu.fpscr,
            };
            let address = n!().wrapping_sub(4);
            store!(u32, address, value);
            n!() = address;
        }
        k::LdsMach => cpu.mach = n!(),
        k::LdsMacl => cpu.macl = n!(),
        k::LdsPr => cpu.pr = n!(),
        k::LdsFpul => cpu.fpul = n!(),
        k::LdsFpscr => cpu.set_fpscr(n!()),
        k::LdsIncMach | k::LdsIncMacl | k::LdsIncPr | k::LdsIncFpul | k::LdsIncFpscr => {
            let address = n!();
            let value = load!(u32, address);
            n!() = address.wrapping_add(4);
            match op.kind() {
                k::LdsIncMach => cpu.mach = value,
                k::LdsIncMacl => cpu.macl = value,
                k::LdsIncPr => cpu.pr = value,
                k::LdsIncFpul => cpu.fpul = value,
                _ => cpu.set_fpscr(value),
            }
        }
        k::Stc => {
            cpu.t = *t;
            n!() = cpu.control(op.m() as u32);
        }
        k::StcDec => {
            cpu.t = *t;
            let value = cpu.control(op.m() as u32);
            let address = n!().wrapping_sub(4);
            store!(u32, address, value);
            n!() = address;
        }
        k::Ldc => cpu.set_control(op.m() as u32 & 15, n!()),
        k::LdcInc => {
            let address = n!();
            let value = load!(u32, address);
            n!() = address.wrapping_add(4);
            cpu.set_control(op.m() as u32, value);
        }

        k::Fldi0 => cpu.f[op.n()] = 0,
        k::Fldi1 => cpu.f[op.n()] = 0x3F80_0000,
        k::FmovReg => {
            if cpu.fpscr & fpscr::PAIRS == 0 {
                cpu.f[op.n()] = cpu.f[op.m()];
            } else {
                let (n, m) = (moved_pair(op.n()), moved_pair(op.m()));
                [cpu.f[n], cpu.f[n + 1]] = [cpu.f[m], cpu.f[m + 1]];
            }
        }
        k::Flds => cpu.fpul = cpu.f[op.n()],
        k::Fsts => cpu.f[op.n()] = cpu.fpul,
        // The sign is in the first register of 64 bits, too.
        k::Fabs => cpu.f[op.n()] &= !(1 << 31),
        k::Fneg => cpu.f[op.n()] ^= 1 << 31,
        k::FmovLoad => load_float!(m!()),
        k::FmovLoadIndex => load_float!(m!().wrapping_add(cpu.r[0])),
        k::FmovLoadInc => {
            let address = m!();
            load_float!(address);
            m!() = address.wrapping_add(float_step!());
        }
        k::FmovStore => store_float!(n!()),
        k::FmovStoreIndex => store_float!(n!().wrapping_add(cpu.r[0])),
        k::FmovStoreDec => {
            let address = n!().wrapping_sub(float_step!());
            store_float!(address);
            n!() = address;
        }
        k::Fadd => calculate!(fpu::add, Add),
        k::Fsub => calculate!(fpu::sub, Sub),
        k::Fmul => calculate!(fpu::mul, Mul),
        k::Fdiv => calculate!(fpu::div, Div),
        k::FcmpEq => {
            flag!(if cpu.fpscr & fpscr::DOUBLE == 0 {
                fpu::equal(cpu.f[op.n()], cpu.f[op.m()])
            } else {
                fpu::equal64(pair(&cpu.f, op.n()), pair(&cpu.f, op.m()))
            });
        }
        k::FcmpGt => {
            flag!(if cpu.fpscr & fpscr::DOUBLE == 0 {
                fpu::greater(cpu.f[op.n()], cpu.f[op.m()])
            } else {
                fpu::greater64(pair(&cpu.f, op.n()), pair(&cpu.f, op.m()))
            });
        }
        k::Fmac => {
            let (n, m) = (op.n(), op.m());
            cpu.f[n] = fpu::mul_add(cpu.f[0], cpu.f[m], cpu.f[n], cpu.fpscr);
        }
        k::Fsqrt => {
            let n = op.n();
            if cpu.fpscr & fpscr::DOUBLE == 0 {
                cpu.f[n] = fpu::sqrt(cpu.f[n], cpu.fpscr);
            } else {
                double(cpu, fpu::Double::Sqrt, n, n);
            }
        }
        k::FloatFpul => {
            if cpu.fpscr & fpscr::DOUBLE == 0 {
                cpu.f[op.n()] = fpu::from_integer(cpu.fpul, cpu.fpscr);
            } else {
                set_pair(&mut cpu.f, op.n(), fpu::from_integer64(cpu.fpul));
            }
        }
        k::Ftrc => {
            cpu.fpul = if cpu.fpscr & fpscr::DOUBLE == 0 {
                fpu::to_integer(cpu.f[op.n()])
            } else {
                fpu::to_integer64(pair(&cpu.f, op.n()))
            };
        }
        k::Fcnvds => cpu.fpul = fpu::narrow(pair(&cpu.f, op.n()), cpu.fpscr),
        k::Fcnvsd => set_pair(&mut cpu.f, op.n(), fpu::widen(cpu.fpul)),
        k::Fipr => {
            let (n, m) = (op.n() / 4, op.m() / 4);
            let vectors = cpu.f.as_chunks::<4>().0;
            cpu.f[n * 4 + 3] = fpu::inner_product(&vectors[n], &vectors[m]);
        }
        k::Ftrv => {
            let (front, back) = cpu.f.split_at_mut(16);
            let vector = &mut front.as_chunks_mut::<4>().0[op.n() / 4];
            if let Some(matrix) = back.first_chunk() {
                *vector = fpu::transform(matrix, vector);
            }
        }
        k::Fsca => set_pair(&mut cpu.f, op.n(), bus.sines.both(cpu.fpul)),
        k::Fsrra => cpu.f[op.n()] = fpu::inverse_sqrt(cpu.f[op.n()]),
        k::Frchg => {
            cpu.swap_float_banks();
            cpu.fpscr ^= fpscr::BANK;
        }
        k::Fschg => cpu.fpscr ^= fpscr::PAIRS,
        _ => after = After::NotPlain,
    }
    after
}

#[inline(never)]
fn double(cpu: &mut Cpu, what: fpu::Double, n: usize, m: usize) {
    let value = fpu::calculate64(what, pair(&cpu.f, n), pair(&cpu.f, m));
    set_pair(&mut cpu.f, n, value);
}

/// Loads from anywhere but main memory.
#[inline(never)]
fn load_elsewhere(
    cpu: &mut Cpu,
    memory: Memory<'_>,
    bus: &mut Bus,
    address: u32,
    size: u32,
) -> u32 {
    if address & (size - 1) != 0 {
        cpu.fault = exception::BAD_LOAD;
        bus.looks_at_fault();
        return 0;
    }
    if address >= 0xFF00_0000 {
        if let Some(value) = own_register(cpu, address) {
            return *value;
        }
    }
    bus.read(memory, address, size)
}

/// Whether a store goes into one of the two store queues.
#[inline(always)]
fn is_queue(address: u32, size: u32) -> bool {
    address >> 26 == 0xE0 >> 2 && size == 4 && address & 3 == 0
}

/// Stores to anywhere but main memory.
#[inline(never)]
fn store_elsewhere(
    cpu: &mut Cpu,
    memory: Memory<'_>,
    bus: &mut Bus,
    address: u32,
    size: u32,
    value: u32,
) {
    // The store queues come first: most vertices go through them.
    if is_queue(address, size) {
        cpu.queues[address as usize >> 2 & 15] = value;
        return;
    }
    if address & (size - 1) != 0 {
        cpu.fault = exception::BAD_STORE;
        bus.looks_at_fault();
        return;
    }
    if address >= 0xFF00_0000 {
        if let Some(register) = own_register(cpu, address) {
            *register = value;
            return;
        }
    }
    bus.write(memory, address, size, value);
}

/// Registers in memory that belong to the processor itself.
fn own_register(cpu: &mut Cpu, address: u32) -> Option<&mut u32> {
    Some(match address {
        0xFF00_0020 => &mut cpu.tra,
        0xFF00_0024 => &mut cpu.expevt,
        0xFF00_0028 => &mut cpu.intevt,
        _ => return None,
    })
}

const _: () = assert!(control::BANK == 8);
