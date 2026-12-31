//! What each instruction does that is no jump. Used by the main loop, and for single ones.

use crate::bus::Bus;
use crate::cpu::{control, Cpu};
use crate::fpu::{self, number, register, CONDITION};
use crate::memory::{in_ram, Memory, OPS, PIECE};
use crate::op::{kind as k, Op, HI, LO};
use crate::vfpu;

/// What the main loop has to do after an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum After {
    Nothing,
    /// Decoded code has changed. What was decoded behind this instruction is in here.
    NewCode(Op),
    /// It is a jump or something else for the main loop. Nothing has been done.
    NotPlain,
    /// The quick way does not know this case. Nothing has been done.
    Rare,
}

/// Tells the memory that marked pieces have changed.
#[inline(never)]
fn touch(memory: &mut Memory<'_>, place: usize, size: usize, next: usize) -> After {
    let next = Op(memory.ops[next % OPS]);
    if memory.touch(place, size) {
        After::NewCode(next)
    } else {
        After::Nothing
    }
}

/// Runs the instruction at `at - 1`. With `QUICK` it leaves alone what is rare and needs functions
/// of its own: other memory, and code that changes.
#[inline(always)]
pub fn run<const QUICK: bool>(
    op: Op,
    at: usize,
    cpu: &mut Cpu,
    memory: &mut Memory<'_>,
    bus: &mut Bus,
) -> After {
    let mut after = After::Nothing;
    macro_rules! s {
        () => {
            cpu.r[op.s()]
        };
    }
    macro_rules! t {
        () => {
            cpu.r[op.t()]
        };
    }
    macro_rules! set {
        ($value:expr) => {{
            let value: u32 = $value;
            cpu.r[op.d()] = value;
        }};
    }
    macro_rules! load {
        ($kind:ty, $address:expr) => {{
            const SIZE: usize = std::mem::size_of::<$kind>();
            let address: u32 = $address;
            if let Some(place) = in_ram(address, SIZE) {
                let mut bytes = [0; SIZE];
                bytes.copy_from_slice(&memory.ram[place..place + SIZE]);
                <$kind>::from_le_bytes(bytes)
            } else if QUICK {
                return After::Rare;
            } else {
                bus.load(address, SIZE as u32) as $kind
            }
        }};
    }
    macro_rules! store {
        ($kind:ty, $address:expr, $value:expr) => {{
            const SIZE: usize = std::mem::size_of::<$kind>();
            let address: u32 = $address;
            let value: $kind = $value;
            if let Some(place) = in_ram(address, SIZE) {
                // Only programs with a mistake use others, and this one is in one piece.
                let place = place & !(SIZE - 1);
                if QUICK && memory.marks[place / PIECE] != 0 {
                    return After::NotPlain;
                }
                memory.ram[place..place + SIZE].copy_from_slice(&value.to_le_bytes());
                if !QUICK && memory.marks[place / PIECE] != 0 {
                    after = touch(memory, place, SIZE, at);
                }
            } else if QUICK {
                return After::Rare;
            } else {
                bus.store(address, SIZE as u32, value.into());
            }
        }};
    }
    macro_rules! address {
        () => {
            s!().wrapping_add(op.number())
        };
    }
    macro_rules! float {
        ($a:ident $operator:tt $b:ident) => {{
            let ($a, $b) = (number(cpu.f[op.s() & 31]), number(cpu.f[op.t() & 31]));
            cpu.f[op.d() & 31] = register($a $operator $b);
        }};
    }
    macro_rules! float_bits {
        ($what:expr) => {
            cpu.f[op.d() & 31] = $what(cpu.f[op.s() & 31])
        };
    }
    macro_rules! wide {
        () => {
            u64::from(cpu.r[HI]) << 32 | u64::from(cpu.r[LO])
        };
    }
    macro_rules! set_wide {
        ($value:expr) => {{
            let value: u64 = $value;
            cpu.r[LO] = value as u32;
            cpu.r[HI] = (value >> 32) as u32;
        }};
    }
    macro_rules! signed_product {
        () => {
            (i64::from(s!() as i32) * i64::from(t!() as i32)) as u64
        };
    }
    macro_rules! product {
        () => {
            u64::from(s!()) * u64::from(t!())
        };
    }
    macro_rules! vector_each {
        ($a:ident $operator:tt $b:ident) => {{
            let size = op.size();
            let $a = vfpu::load_numbers(&cpu.v, op.vs(), size);
            let $b = vfpu::load_numbers(&cpu.v, op.vt(), size);
            let mut value = [0; 4];
            for i in 0..4 {
                value[i] = vfpu::register($a[i] $operator $b[i]);
            }
            vfpu::store(&mut cpu.v, op.vd(), size, &value);
        }};
    }
    /// A matrix, by its rows, times a vector.
    macro_rules! transform {
        ($order:literal, $change:expr) => {{
            let mut vector = vfpu::load_numbers(&cpu.v, op.vt(), $order);
            $change(&mut vector);
            let mut value = [0; 4];
            for i in 0..=$order {
                let row = vfpu::load_numbers(&cpu.v, vfpu::line(op.vs(), i), $order);
                value[i] = vfpu::register(vfpu::dot(&row, &vector, $order));
            }
            vfpu::store(&mut cpu.v, op.vd(), $order, &value);
        }};
    }
    match op.kind() {
        k::Nop | k::Cache => {}
        k::Const => set!(op.value()),
        k::Move => set!(s!()),
        k::Addu => set!(s!().wrapping_add(t!())),
        k::Subu => set!(s!().wrapping_sub(t!())),
        k::And => set!(s!() & t!()),
        k::Or => set!(s!() | t!()),
        k::Xor => set!(s!() ^ t!()),
        k::Nor => set!(!(s!() | t!())),
        k::Slt => set!(u32::from((s!() as i32) < t!() as i32)),
        k::Sltu => set!(u32::from(s!() < t!())),
        k::Max => set!((s!() as i32).max(t!() as i32) as u32),
        k::Min => set!((s!() as i32).min(t!() as i32) as u32),
        k::Addiu => set!(s!().wrapping_add(op.number())),
        k::Slti => set!(u32::from((s!() as i32) < op.number() as i32)),
        k::Sltiu => set!(u32::from(s!() < op.number())),
        k::Andi => set!(s!() & op.number()),
        k::Ori => set!(s!() | op.number()),
        k::Xori => set!(s!() ^ op.number()),
        k::Sll => set!(s!() << (op.number() & 31)),
        k::Srl => set!(s!() >> (op.number() & 31)),
        k::Sra => set!((s!() as i32 >> (op.number() & 31)) as u32),
        k::Rotr => set!(s!().rotate_right(op.number() & 31)),
        k::Sllv => set!(s!() << (t!() & 31)),
        k::Srlv => set!(s!() >> (t!() & 31)),
        k::Srav => set!((s!() as i32 >> (t!() & 31)) as u32),
        k::Rotrv => set!(s!().rotate_right(t!() & 31)),
        k::Movz => {
            if t!() == 0 {
                set!(s!());
            }
        }
        k::Movn => {
            if t!() != 0 {
                set!(s!());
            }
        }
        k::Ext => {
            let size = op.number() >> 5 & 31;
            set!(s!() >> (op.number() & 31) & u32::MAX >> (31 - size));
        }
        k::Ins => {
            let (low, high) = (op.number() & 31, op.number() >> 5 & 31);
            let mask = u32::MAX >> (31 - high.saturating_sub(low)) << low;
            set!(cpu.r[op.d()] & !mask | s!() << low & mask);
        }
        k::Seb => set!(s!() as i8 as u32),
        k::Seh => set!(s!() as i16 as u32),
        k::Clz => set!(s!().leading_zeros()),
        k::Clo => set!(s!().leading_ones()),
        k::Wsbh => set!(s!().swap_bytes().rotate_left(16)),
        k::Wsbw => set!(s!().swap_bytes()),
        k::Bitrev => set!(s!().reverse_bits()),
        k::Mult => set_wide!(signed_product!()),
        k::Multu => set_wide!(product!()),
        k::Madd => set_wide!(wide!().wrapping_add(signed_product!())),
        k::Maddu => set_wide!(wide!().wrapping_add(product!())),
        k::Msub => set_wide!(wide!().wrapping_sub(signed_product!())),
        k::Msubu => set_wide!(wide!().wrapping_sub(product!())),
        k::Div => {
            let (a, b) = (s!() as i32, t!() as i32);
            (cpu.r[LO], cpu.r[HI]) = if b == 0 {
                (if a < 0 { 1 } else { u32::MAX }, a as u32)
            } else {
                (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
            };
        }
        k::Divu => {
            let (a, b) = (s!(), t!());
            let quotient = a.checked_div(b).unwrap_or(u32::MAX);
            (cpu.r[LO], cpu.r[HI]) = (quotient, a.checked_rem(b).unwrap_or(a));
        }
        k::Lb => set!(load!(u8, address!()) as i8 as u32),
        k::Lbu => set!(load!(u8, address!()).into()),
        k::Lh => set!(load!(u16, address!()) as i16 as u32),
        k::Lhu => set!(load!(u16, address!()).into()),
        k::Lw | k::Ll => set!(load!(u32, address!())),
        k::Lwl => {
            let address = address!();
            let shift = (address & 3) * 8;
            let word = load!(u32, address & !3);
            set!(cpu.r[op.d()] & 0x00FF_FFFF >> shift | word << (24 - shift));
        }
        k::Lwr => {
            let address = address!();
            let shift = (address & 3) * 8;
            let word = load!(u32, address & !3);
            set!(cpu.r[op.d()] & !(u32::MAX >> shift) | word >> shift);
        }
        k::Sb => store!(u8, address!(), t!() as u8),
        k::Sh => store!(u16, address!(), t!() as u16),
        k::Sw => store!(u32, address!(), t!()),
        k::Swl => {
            let address = address!();
            let shift = (address & 3) * 8;
            let word = load!(u32, address & !3);
            let word = word & 0xFFFF_FF00 << shift | t!() >> (24 - shift);
            store!(u32, address & !3, word);
        }
        k::Swr => {
            let address = address!();
            let shift = (address & 3) * 8;
            let word = load!(u32, address & !3);
            store!(
                u32,
                address & !3,
                word & !(u32::MAX << shift) | t!() << shift
            );
        }
        k::Sc => {
            store!(u32, address!(), t!());
            set!(1);
        }
        k::Lwc1 => cpu.f[op.d() & 31] = load!(u32, address!()),
        k::Swc1 => store!(u32, address!(), cpu.f[op.t() & 31]),
        k::Mfc1 => set!(cpu.f[op.s() & 31]),
        k::Mtc1 => cpu.f[op.d() & 31] = s!(),
        k::Cfc1 => set!(match op.s() {
            31 => cpu.fcr31,
            // The version of the unit.
            0 => 0x3351,
            _ => 0,
        }),
        k::Ctc1 => {
            if op.d() == 31 {
                cpu.fcr31 = s!() & 0x0183_FFFF;
            }
        }
        k::FaddS => float!(a + b),
        k::FsubS => float!(a - b),
        k::FmulS => float!(a * b),
        k::FdivS => float!(a / b),
        k::FsqrtS => float_bits!(|a| register(number(a).sqrt())),
        k::FabsS => float_bits!(|a: u32| a & 0x7FFF_FFFF),
        k::FmovS => float_bits!(|a| a),
        k::FnegS => float_bits!(|a: u32| a ^ 1 << 31),
        k::RoundW => float_bits!(fpu::round),
        k::TruncW => float_bits!(fpu::truncate),
        k::CeilW => float_bits!(fpu::ceil),
        k::FloorW => float_bits!(fpu::floor),
        k::CvtW => cpu.f[op.d() & 31] = fpu::convert(cpu.f[op.s() & 31], cpu.fcr31),
        k::CvtS => float_bits!(|a: u32| register(a as i32 as f32)),
        k::Fcmp => {
            let (a, b) = (cpu.f[op.s() & 31], cpu.f[op.t() & 31]);
            fpu::compare(cpu, a, b, op.number());
        }
        k::LvS => {
            let address = cpu.r[op.vs() & 63].wrapping_add(op.offset());
            let place = vfpu::LANES[0][op.vd()][0];
            cpu.v[usize::from(place) & 127] = load!(u32, address);
        }
        k::SvS => {
            let address = cpu.r[op.vs() & 63].wrapping_add(op.offset());
            let place = vfpu::LANES[0][op.vd()][0];
            store!(u32, address, cpu.v[usize::from(place) & 127]);
        }
        k::LvQ => {
            let address = cpu.r[op.vs() & 63].wrapping_add(op.offset()) & !15;
            let bits = if let Some(place) = in_ram(address, 16) {
                let mut bytes = [0; 16];
                bytes.copy_from_slice(&memory.ram[place..place + 16]);
                u128::from_le_bytes(bytes)
            } else if QUICK {
                return After::Rare;
            } else {
                bus.load_quad(address)
            };
            let value = [0, 32, 64, 96].map(|shift| (bits >> shift) as u32);
            vfpu::store(&mut cpu.v, op.vd(), 3, &value);
        }
        k::SvQ => {
            let address = cpu.r[op.vs() & 63].wrapping_add(op.offset()) & !15;
            let value = vfpu::load(&cpu.v, op.vd(), 3);
            if let Some(place) = in_ram(address, 16) {
                if QUICK && memory.marks[place / PIECE] != 0 {
                    return After::NotPlain;
                }
                let target = &mut memory.ram[place..place + 16];
                for (target, word) in target.as_chunks_mut::<4>().0.iter_mut().zip(value) {
                    target.copy_from_slice(&word.to_le_bytes());
                }
                if !QUICK && memory.marks[place / PIECE] != 0 {
                    after = touch(memory, place, 16, at);
                }
            } else if QUICK {
                return After::Rare;
            } else {
                for (i, word) in value.into_iter().enumerate() {
                    bus.store(address + 4 * i as u32, 4, word);
                }
            }
        }
        k::Mtv => {
            let place = vfpu::LANES[0][op.vd()][0];
            cpu.v[usize::from(place) & 127] = cpu.r[op.vs() & 63];
        }
        k::Mfv => {
            let place = vfpu::LANES[0][op.vs()][0];
            cpu.r[op.vd() & 63] = cpu.v[usize::from(place) & 127];
        }
        k::Vmov => {
            let value = vfpu::load(&cpu.v, op.vs(), op.size());
            vfpu::store(&mut cpu.v, op.vd(), op.size(), &value);
        }
        k::Vzero => vfpu::store(&mut cpu.v, op.vd(), op.size(), &[0; 4]),
        k::Vadd => vector_each!(a + b),
        k::Vsub => vector_each!(a - b),
        k::Vmul => vector_each!(a * b),
        k::Vdot => {
            let size = op.size();
            let a = vfpu::load_numbers(&cpu.v, op.vs(), size);
            let b = vfpu::load_numbers(&cpu.v, op.vt(), size);
            let place = vfpu::LANES[0][op.vd()][0];
            cpu.v[usize::from(place) & 127] = vfpu::register(vfpu::dot(&a, &b, size));
        }
        k::Vscl => {
            let size = op.size();
            let a = vfpu::load_numbers(&cpu.v, op.vs(), size);
            let factor = number(cpu.v[usize::from(vfpu::LANES[0][op.vt()][0]) & 127]);
            let mut value = [0; 4];
            for i in 0..4 {
                value[i] = vfpu::register(a[i] * factor);
            }
            vfpu::store(&mut cpu.v, op.vd(), size, &value);
        }
        k::Vtfm4 => transform!(3, |_: &mut [f32; 4]| {}),
        k::Vhtfm4 => transform!(3, |vector: &mut [f32; 4]| vector[3] = 1.0),
        k::Vtfm3 => transform!(2, |_: &mut [f32; 4]| {}),
        k::Vmmul4 => multiply(cpu, op),
        k::Vfpu => {
            let opcode = op.raw();
            match opcode >> 26 {
                0x35 | 0x3D if QUICK => return After::NotPlain,
                0x35 | 0x3D => after = partial(cpu, memory, bus, opcode, at),
                _ => vfpu::run(cpu, opcode),
            }
        }
        _ => return After::NotPlain,
    }
    after
}

/// Two matrices of 4x4.
#[inline(never)]
fn multiply(cpu: &mut Cpu, op: Op) {
    let rows: [[f32; 4]; 4] =
        std::array::from_fn(|i| vfpu::load_numbers(&cpu.v, vfpu::line(op.vs(), i), 3));
    let columns: [[f32; 4]; 4] =
        std::array::from_fn(|i| vfpu::load_numbers(&cpu.v, vfpu::line(op.vt(), i), 3));
    for (i, column) in columns.iter().enumerate() {
        let mut value = [0; 4];
        for j in 0..4 {
            value[j] = vfpu::register(vfpu::dot(&rows[j], column, 3));
        }
        vfpu::store(&mut cpu.v, vfpu::line(op.vd(), i), 3, &value);
    }
}

/// `lvl.q`, `lvr.q`, `svl.q` and `svr.q`: a part of a vector.
#[inline(never)]
fn partial(cpu: &mut Cpu, memory: &mut Memory<'_>, bus: &mut Bus, opcode: u32, at: usize) -> After {
    let base = cpu.r[opcode as usize >> 21 & 31];
    let address = base.wrapping_add(opcode as i16 as u32 & !3);
    let register = (opcode >> 16 & 31 | (opcode & 1) << 5) as usize;
    let lanes = vfpu::LANES[3][register];
    let mut after = After::Nothing;
    for (element, address) in vfpu::partial(address, opcode & 2 != 0) {
        let place = usize::from(lanes[element]) & 127;
        if opcode >> 26 == 0x35 {
            cpu.v[place] = match in_ram(address, 4) {
                Some(_) => memory.opcode((address as usize & (OPS * 4 - 1)) / 4),
                None => bus.load(address, 4),
            };
        } else if let Some(target) = in_ram(address, 4) {
            memory.ram[target..target + 4].copy_from_slice(&cpu.v[place].to_le_bytes());
            if memory.marks[target / PIECE] != 0 && after == After::Nothing {
                after = touch(memory, target, 4, at);
            }
        } else {
            bus.store(address, 4, cpu.v[place]);
        }
    }
    after
}

/// Whether a branch is taken, and where it goes, for all jumps, by their opcode. The second
/// number tells whether the instruction behind it runs in any case.
pub fn decide(cpu: &mut Cpu, opcode: u32, address: u32) -> (Option<u32>, bool) {
    let r = &cpu.r;
    let (s, t) = (r[opcode as usize >> 21 & 31], r[opcode as usize >> 16 & 31]);
    let next = address.wrapping_add(4);
    let near = next.wrapping_add((opcode as i16 as i32 as u32) << 2);
    let far = next & 0xF000_0000 | (opcode & 0x3FF_FFFF) << 2;
    let how = opcode >> 16 & 31;
    let (is_taken, target, always, link) = match opcode >> 26 {
        0 => {
            let link = if opcode & 63 == 9 {
                opcode as usize >> 11 & 31
            } else {
                0
            };
            (true, s, true, link)
        }
        1 => {
            let link = if how & 16 != 0 { 31 } else { 0 };
            (
                (s as i32) < 0 && how & 1 == 0 || s as i32 >= 0 && how & 1 != 0,
                near,
                how & 2 == 0,
                link,
            )
        }
        2 => (true, far, true, 0),
        3 => (true, far, true, 31),
        first @ (4 | 0x14) => (s == t, near, first == 4, 0),
        first @ (5 | 0x15) => (s != t, near, first == 5, 0),
        first @ (6 | 0x16) => (s as i32 <= 0, near, first == 6, 0),
        first @ (7 | 0x17) => (s as i32 > 0, near, first == 7, 0),
        0x11 => {
            let is_set = cpu.fcr31 & CONDITION != 0;
            (is_set == (how & 1 != 0), near, how & 2 == 0, 0)
        }
        // Of the vector unit.
        _ => {
            let is_set = cpu.vc[control::CC] >> (how >> 2 & 7) & 1 != 0;
            (is_set == (how & 1 != 0), near, how & 2 == 0, 0)
        }
    };
    if link != 0 {
        cpu.r[link] = address.wrapping_add(8);
    }
    (is_taken.then_some(target), always)
}
