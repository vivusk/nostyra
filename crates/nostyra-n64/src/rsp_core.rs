//! The inside of the RSP: its registers and data memory, and what each instruction does.

use crate::rsp_memory::{lane_byte, set_lane_byte};
use crate::rsp_op::{Kind, Op};
use crate::vector::{DivideTables, Lanes, VectorUnit};
use crate::vector_spread::{eight, four, one, spread, two};

/// What `run` returns if there was no jump.
pub const NO_JUMP: u32 = u32::MAX;

pub struct Core {
    /// The bytes in the order of the console.
    pub dmem: [u8; 4096],
    pub r: [u32; 64],
    pub vector: VectorUnit,
    tables: DivideTables,
    pub status: u32,
    pub semaphore: bool,
    pub dma_memory: u32,
    pub dma_ram: u32,
}

impl Core {
    pub fn new() -> Self {
        Self {
            dmem: [0; 4096],
            r: [0; 64],
            vector: VectorUnit::new(),
            tables: DivideTables::new(),
            status: crate::rsp::sp_status::HALTED,
            semaphore: false,
            dma_memory: 0,
            dma_ram: 0,
        }
    }

    /// The registers that both processors see.
    pub fn read_register(&mut self, register: u8) -> u32 {
        match register {
            0 => self.dma_memory,
            1 => self.dma_ram,
            2 | 3 => 0xFF8,
            4 => self.status,
            // Copies take no time here: never full, never busy.
            7 => std::mem::replace(&mut self.semaphore, true).into(),
            _ => 0,
        }
    }

    /// Those that start nothing. The others are written in `Console`.
    pub fn write_register(&mut self, register: u8, value: u32) {
        match register {
            0 => self.dma_memory = value & 0x1FF8,
            1 => self.dma_ram = value & 0x00FF_FFF8,
            7 => self.semaphore = false,
            _ => {}
        }
    }

    #[inline(always)]
    fn bytes<const N: usize>(&self, at: u32) -> [u8; N] {
        let at = at as usize & 0xFFF;
        match self.dmem.get(at..at + N) {
            Some(bytes) => std::array::from_fn(|n| bytes[n]),
            None => std::array::from_fn(|n| self.dmem[(at + n) & 0xFFF]),
        }
    }

    #[inline(always)]
    fn set_bytes<const N: usize>(&mut self, at: u32, bytes: [u8; N]) {
        let at = at as usize & 0xFFF;
        match self.dmem.get_mut(at..at + N) {
            Some(target) => target.copy_from_slice(&bytes),
            None => {
                for (n, byte) in bytes.into_iter().enumerate() {
                    self.dmem[(at + n) & 0xFFF] = byte;
                }
            }
        }
    }

    /// Carries out some instructions in a row. Returns where a jump among them leads to.
    #[inline(always)]
    pub fn run(&mut self, ops: &[Op]) -> u32 {
        #[cfg(not(target_arch = "wasm32"))]
        return crate::rsp_chain::run(self, ops, NO_JUMP);
        #[cfg(target_arch = "wasm32")]
        ops.iter()
            .fold(NO_JUMP, |target, op| self.one(op.kind, op, target))
    }

    /// Carries out one instruction of this kind. Returns where it leads to if it jumps, and
    /// otherwise `target`.
    #[inline(always)]
    pub fn one(&mut self, kind: Kind, op: &Op, mut target: u32) -> u32 {
        {
            macro_rules! a {
                () => {
                    self.r[usize::from(op.a & 63)]
                };
            }
            macro_rules! b {
                () => {
                    self.r[usize::from(op.b & 63)]
                };
            }
            macro_rules! set {
                ($value:expr) => {{
                    let value: u32 = $value;
                    self.r[usize::from(op.c & 63)] = value;
                }};
            }
            macro_rules! branch {
                ($condition:expr) => {
                    if $condition {
                        target = op.imm & 0x3FF;
                    }
                };
            }
            macro_rules! address {
                () => {
                    a!().wrapping_add(op.imm)
                };
            }
            // Operations with two vectors come in four kinds, one for each way to spread the
            // second one: then a constant order of lanes is all that is left of it.
            macro_rules! run {
                (
                    { $($others:tt)* }
                    $($eight:ident $four:ident $two:ident $one:ident =>
                        |$unit:ident, $x:ident, $y:ident| $value:expr;)*
                ) => {
                    match kind {
                        $($others)*
                        $(
                            Kind::$eight => run!(@ $unit, $x, $y, $value, eight),
                            Kind::$four => run!(@ $unit, $x, $y, $value, four),
                            Kind::$two => run!(@ $unit, $x, $y, $value, two),
                            Kind::$one => run!(@ $unit, $x, $y, $value, one),
                        )*
                    }
                };
                (@ $unit:ident, $x:ident, $y:ident, $value:expr, $spread:ident) => {{
                    let $unit = &mut self.vector;
                    let $x = $unit.v[usize::from(op.a & 31)];
                    let $y = $spread(&$unit.v[usize::from(op.b & 31)], op.imm as usize);
                    let result: Lanes = $value;
                    $unit.v[usize::from(op.c & 31)] = result;
                }};
            }

            run! {{
                // The last three are for the rest of the machine, behind the block.
                Kind::Undecoded
                | Kind::Nop
                | Kind::Break
                | Kind::MoveFromCop0
                | Kind::MoveToCop0 => {}
                Kind::Set => set!(op.imm),
                Kind::AddImm => set!(a!().wrapping_add(op.imm)),
                Kind::SltImm => set!(((a!() as i32) < op.imm as i32).into()),
                Kind::SltuImm => set!((a!() < op.imm).into()),
                Kind::AndImm => set!(a!() & op.imm),
                Kind::OrImm => set!(a!() | op.imm),
                Kind::XorImm => set!(a!() ^ op.imm),
                Kind::Add => set!(a!().wrapping_add(b!())),
                Kind::Sub => set!(a!().wrapping_sub(b!())),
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
                Kind::Jump => target = op.imm & 0x3FF,
                Kind::JumpLink => {
                    set!(op.imm >> 16);
                    target = op.imm & 0x3FF;
                }
                Kind::JumpRegister => target = a!() >> 2 & 0x3FF,
                Kind::JumpRegisterLink => {
                    target = a!() >> 2 & 0x3FF;
                    set!(op.imm >> 16);
                }
                Kind::BranchEqual => branch!(a!() == b!()),
                Kind::BranchNotEqual => branch!(a!() != b!()),
                Kind::BranchNotPositive => branch!(a!() as i32 <= 0),
                Kind::BranchPositive => branch!(a!() as i32 > 0),
                Kind::BranchNegative | Kind::BranchNotNegative => {
                    branch!(((a!() as i32) < 0) == (kind == Kind::BranchNegative));
                    set!(op.imm >> 16);
                }
                Kind::LoadByte => set!(self.bytes::<1>(address!())[0] as i8 as u32),
                Kind::LoadByteUnsigned => set!(self.bytes::<1>(address!())[0].into()),
                Kind::LoadHalf => set!(i16::from_be_bytes(self.bytes(address!())) as u32),
                Kind::LoadHalfUnsigned => {
                    set!(u16::from_be_bytes(self.bytes(address!())).into())
                }
                Kind::LoadWord => set!(u32::from_be_bytes(self.bytes(address!()))),
                Kind::StoreByte => self.set_bytes(address!(), [b!() as u8]),
                Kind::StoreHalf => self.set_bytes(address!(), (b!() as u16).to_be_bytes()),
                Kind::StoreWord => self.set_bytes(address!(), b!().to_be_bytes()),
                Kind::MoveFromSp => set!(self.read_register(op.a)),
                Kind::MoveToSp => self.write_register(op.a, b!()),
                Kind::MoveFromVector => {
                    let v = &self.vector.v[usize::from(op.b & 31)];
                    let value = u16::from_be_bytes([
                        lane_byte(v, op.imm as usize),
                        lane_byte(v, op.imm as usize + 1),
                    ]);
                    set!(value as i16 as u32);
                }
                Kind::MoveToVector => {
                    let value = (a!() as u16).to_be_bytes();
                    let v = &mut self.vector.v[usize::from(op.b & 31)];
                    set_lane_byte(v, op.imm as usize, value[0]);
                    if op.imm < 15 {
                        set_lane_byte(v, op.imm as usize + 1, value[1]);
                    }
                }
                Kind::MoveFromControl => set!(self.vector.control(op.a) as i16 as u32),
                Kind::MoveToControl => {
                    let value = a!() as u16;
                    self.vector.set_control(op.b, value);
                }
                Kind::LoadQuad => {
                    let at = address!();
                    if at & 15 == 0 {
                        let at = at as usize & 0xFF0;
                        let bytes = &self.dmem[at..at + 16];
                        let lanes = bytes.as_chunks().0;
                        self.vector.v[usize::from(op.b & 31)] =
                            std::array::from_fn(|i| u16::from_be_bytes(lanes[i]));
                    } else {
                        self.load_begin(op.b, at);
                    }
                }
                Kind::StoreQuad => {
                    let at = address!();
                    if at & 15 == 0 {
                        let at = at as usize & 0xFF0;
                        let v = &self.vector.v[usize::from(op.b & 31)];
                        let target = self.dmem[at..at + 16].as_chunks_mut().0;
                        for (bytes, lane) in target.iter_mut().zip(v) {
                            *bytes = lane.to_be_bytes();
                        }
                    } else {
                        self.store_begin(op.b, at);
                    }
                }
                Kind::LoadDouble => {
                    let bytes = self.bytes::<8>(address!());
                    let first = usize::from(op.c & 4);
                    let v = &mut self.vector.v[usize::from(op.b & 31)];
                    for i in 0..4 {
                        v[first + i] = u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]]);
                    }
                }
                Kind::StoreDouble => {
                    let first = usize::from(op.c & 4);
                    let v = &self.vector.v[usize::from(op.b & 31)];
                    let bytes: [u8; 8] =
                        std::array::from_fn(|i| (v[first + i / 2] >> (8 * (1 - i % 2))) as u8);
                    self.set_bytes(address!(), bytes);
                }
                Kind::LoadShort => {
                    let value = u16::from_be_bytes(self.bytes(address!()));
                    self.vector.v[usize::from(op.b & 31)][usize::from(op.c & 7)] = value;
                }
                Kind::StoreShort => {
                    let value = self.vector.v[usize::from(op.b & 31)][usize::from(op.c & 7)];
                    self.set_bytes(address!(), value.to_be_bytes());
                }
                Kind::LoadLong => {
                    let [a, b, c, d] = self.bytes(address!());
                    let first = usize::from(op.c & 7).min(6);
                    let v = &mut self.vector.v[usize::from(op.b & 31)];
                    v[first] = u16::from_be_bytes([a, b]);
                    v[first + 1] = u16::from_be_bytes([c, d]);
                }
                Kind::StoreLong => {
                    let first = usize::from(op.c & 7).min(6);
                    let v = &self.vector.v[usize::from(op.b & 31)];
                    let whole = u32::from(v[first]) << 16 | u32::from(v[first + 1]);
                    self.set_bytes(address!(), whole.to_be_bytes());
                }
                Kind::LoadPacked => {
                    let bytes = self.bytes::<8>(address!());
                    self.vector.v[usize::from(op.b & 31)] =
                        bytes.map(|byte| u16::from(byte) << (op.c & 15));
                }
                Kind::StorePacked => {
                    let v = self.vector.v[usize::from(op.b & 31)];
                    self.set_bytes(address!(), v.map(|lane| (lane >> (op.c & 15)) as u8));
                }
                Kind::LoadRest => self.load_rest(op.b, address!()),
                Kind::StoreRest => self.store_rest(op.b, address!()),
                Kind::VectorLoad => self.load_vector(op.imm),
                Kind::VectorStore => self.store_vector(op.imm),
                Kind::Vsar => {
                    self.vector.v[usize::from(op.c & 31)] =
                        self.vector.accumulator_part(op.imm as u8);
                }
                Kind::Vmov => {
                    let source = self.vector.v[usize::from(op.b & 31)];
                    self.vector.low = spread(&source, (op.imm >> 4 & 15) as usize);
                    self.vector.v[usize::from(op.c & 31)][usize::from(op.a & 7)] =
                        source[(op.imm & 7) as usize];
                }
                Kind::DivideHigh => {
                    let source = self.vector.v[usize::from(op.b & 31)];
                    let unit = &mut self.vector;
                    unit.low = spread(&source, (op.imm >> 4 & 15) as usize);
                    unit.divide_in = source[(op.imm & 7) as usize];
                    unit.divide_long = true;
                    unit.v[usize::from(op.c & 31)][usize::from(op.a & 7)] = unit.divide_out;
                }
                Kind::Divide => self.divide(op),
                Kind::VectorOther => self.vector_other(op),
                }
                Vmulf VmulfFour VmulfTwo VmulfOne => |unit, x, y| unit.multiply_fractions(&x, &y, false, false);
                Vmulu VmuluFour VmuluTwo VmuluOne => |unit, x, y| unit.multiply_fractions(&x, &y, false, true);
                Vmacf VmacfFour VmacfTwo VmacfOne => |unit, x, y| unit.multiply_fractions(&x, &y, true, false);
                Vmacu VmacuFour VmacuTwo VmacuOne => |unit, x, y| unit.multiply_fractions(&x, &y, true, true);
                Vmudl VmudlFour VmudlTwo VmudlOne => |unit, x, y| unit.multiply_low(&x, &y, false);
                Vmadl VmadlFour VmadlTwo VmadlOne => |unit, x, y| unit.multiply_low(&x, &y, true);
                Vmudm VmudmFour VmudmTwo VmudmOne => |unit, x, y| unit.multiply_mid(&x, &y, false);
                Vmadm VmadmFour VmadmTwo VmadmOne => |unit, x, y| unit.multiply_mid(&x, &y, true);
                Vmudn VmudnFour VmudnTwo VmudnOne => |unit, x, y| unit.multiply_mid_low(&x, &y, false);
                Vmadn VmadnFour VmadnTwo VmadnOne => |unit, x, y| unit.multiply_mid_low(&x, &y, true);
                Vmudh VmudhFour VmudhTwo VmudhOne => |unit, x, y| unit.multiply_high(&x, &y, false);
                Vmadh VmadhFour VmadhTwo VmadhOne => |unit, x, y| unit.multiply_high(&x, &y, true);
                Vadd VaddFour VaddTwo VaddOne => |unit, x, y| unit.add(&x, &y);
                Vsub VsubFour VsubTwo VsubOne => |unit, x, y| unit.subtract(&x, &y);
                Vaddc VaddcFour VaddcTwo VaddcOne => |unit, x, y| unit.add_with_carry(&x, &y);
                Vsubc VsubcFour VsubcTwo VsubcOne => |unit, x, y| unit.subtract_with_carry(&x, &y);
                Vlt VltFour VltTwo VltOne => |unit, x, y| unit.less_than(&x, &y);
                Veq VeqFour VeqTwo VeqOne => |unit, x, y| unit.equal(&x, &y);
                Vne VneFour VneTwo VneOne => |unit, x, y| unit.not_equal(&x, &y);
                Vge VgeFour VgeTwo VgeOne => |unit, x, y| unit.greater_or_equal(&x, &y);
                Vcl VclFour VclTwo VclOne => |unit, x, y| unit.clip_low(&x, &y);
                Vch VchFour VchTwo VchOne => |unit, x, y| unit.clip_high(&x, &y);
                Vmrg VmrgFour VmrgTwo VmrgOne => |unit, x, y| unit.merge(&x, &y);
                Vand VandFour VandTwo VandOne => |unit, x, y| unit.logic(&x, &y, |x, y| x & y);
                Vnand VnandFour VnandTwo VnandOne => |unit, x, y| unit.logic(&x, &y, |x, y| !(x & y));
                Vor VorFour VorTwo VorOne => |unit, x, y| unit.logic(&x, &y, |x, y| x | y);
                Vnor VnorFour VnorTwo VnorOne => |unit, x, y| unit.logic(&x, &y, |x, y| !(x | y));
                Vxor VxorFour VxorTwo VxorOne => |unit, x, y| unit.logic(&x, &y, |x, y| x ^ y);
                Vnxor VnxorFour VnxorTwo VnxorOne => |unit, x, y| unit.logic(&x, &y, |x, y| !(x ^ y));
                Vabs VabsFour VabsTwo VabsOne => |unit, x, y| unit.absolute(&x, &y);
                Vcr VcrFour VcrTwo VcrOne => |unit, x, y| unit.clip_ones(&x, &y);
            }
        }
        target
    }

    #[inline(never)]
    fn divide(&mut self, op: &Op) {
        let source = self.vector.v[usize::from(op.b & 31)];
        let input = source[(op.imm & 7) as usize];
        let v = &mut self.vector;
        let whole = if op.imm & 1 << 8 != 0 && v.divide_long {
            (u32::from(v.divide_in) << 16 | u32::from(input)) as i32
        } else {
            i32::from(input as i16)
        };
        let result = self.tables.divide(whole, op.imm & 1 << 9 != 0);
        v.divide_long = false;
        v.divide_out = (result >> 16) as u16;
        v.low = spread(&source, (op.imm >> 4 & 15) as usize);
        v.v[usize::from(op.c & 31)][usize::from(op.a & 7)] = result as u16;
    }

    #[inline(never)]
    fn vector_other(&mut self, op: &Op) {
        let element = (op.imm >> 21 & 15) as usize;
        let x = self.vector.v[usize::from(op.a & 31)];
        let y = spread(&self.vector.v[usize::from(op.b & 31)], element);
        let v = &mut self.vector;
        let shift = op.a & 1 != 0;
        let result = match op.imm & 0x3F {
            0x02 => v.round(&y, shift, true),
            0x0A => v.round(&y, shift, false),
            0x03 => v.multiply_quantised(&x, &y),
            0x0B => v.go_on_quantised(),
            _ => {
                // Unused codes leave a sum in the accumulator.
                v.low = std::array::from_fn(|i| x[i].wrapping_add(y[i]));
                [0; 8]
            }
        };
        v.v[usize::from(op.c & 31)] = result;
    }
}
