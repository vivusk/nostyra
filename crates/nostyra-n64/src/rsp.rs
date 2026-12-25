//! The RSP: its memory, registers and the run loop.
//!
//! It runs the microcode of the game itself. It works in slices behind the CPU, whose ends
//! depend on the emulated clock only.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console};
use crate::memory::RAM;
use crate::rsp_op::{decode, is_vector, pairs, Kind, Op};
use crate::save_state::fields;
use crate::vector::{spread, DivideTables, Lanes, VectorUnit};

const WORDS: usize = 1024;

pub struct Rsp {
    /// Both memories hold the bytes in the order of the console.
    pub dmem: [u8; 4096],
    pub imem: [u8; 4096],
    ops: Box<[Op; WORDS]>,
    /// Cycles of each instruction: 0 if it runs together with the one before.
    costs: Box<[u8; WORDS]>,
    r: [u32; 64],
    pub vector: VectorUnit,
    pub tables: DivideTables,
    /// The next instruction and the one behind it, as indices.
    next: u32,
    after: u32,
    pub status: u32,
    semaphore: bool,
    dma_memory: u32,
    dma_ram: u32,
    /// How far it has come. One cycle of the CPU is 2 here, one of its own 3.
    time: u64,
}

pub mod sp_status {
    pub const HALTED: u32 = 1;
    pub const BROKE: u32 = 1 << 1;
    pub const INTERRUPT_ON_BREAK: u32 = 1 << 6;
}
use sp_status::*;

/// Why the run loop stopped.
enum Stop {
    Time,
    Broke,
    /// An access to COP0, which reaches the rest of the machine.
    Cop0(Op),
}

impl Rsp {
    pub fn new() -> Self {
        Self {
            dmem: [0; 4096],
            imem: [0; 4096],
            ops: Box::new([Op::UNDECODED; WORDS]),
            costs: Box::new([0; WORDS]),
            r: [0; 64],
            vector: VectorUnit::new(),
            tables: DivideTables::new(),
            next: 0,
            after: 1,
            status: HALTED,
            semaphore: false,
            dma_memory: 0,
            dma_ram: 0,
            time: 0,
        }
    }

    /// The registers as the loader of the 6105 leaves them. It runs a program here that is
    /// made of what the PIF left behind, which we do not have. Both Zelda games look for its
    /// results (the first lines of their microcode name the values), and from time to time
    /// make the RDP draw garbage over the program if they are not there.
    pub fn leave_as_6105(&mut self) {
        self.r[4] = 0x03A0_4820;
        self.r[5] = 0x0004_C000;
        self.r[6] = 0x2529_0004;
        self.r[11] = 0x0000_03D8;
        self.vector.v[13][0] = 0x1234;
    }

    pub fn is_halted(&self) -> bool {
        self.status & HALTED != 0
    }

    pub fn pc(&self) -> u32 {
        self.next * 4
    }

    pub fn set_pc(&mut self, value: u32) {
        self.next = value >> 2 & 0x3FF;
        self.after = (self.next + 1) & 0x3FF;
    }

    fn opcode(&self, index: usize) -> u32 {
        let at = (index & (WORDS - 1)) * 4;
        u32::from_be_bytes(std::array::from_fn(|n| self.imem[at + n]))
    }

    pub fn read_memory(&self, at: u32) -> u32 {
        let memory = if at & 0x1000 == 0 {
            &self.dmem
        } else {
            &self.imem
        };
        let at = at as usize & 0xFFC;
        u32::from_be_bytes(std::array::from_fn(|n| memory[at + n]))
    }

    pub fn write_memory(&mut self, at: u32, value: u32) {
        let place = at as usize & 0xFFC;
        if at & 0x1000 == 0 {
            self.dmem[place..place + 4].copy_from_slice(&value.to_be_bytes());
        } else {
            self.imem[place..place + 4].copy_from_slice(&value.to_be_bytes());
            self.forget(place, 4);
        }
    }

    /// Forgets decoded instructions, and the cost of the one behind them.
    fn forget(&mut self, at: usize, length: usize) {
        let first = at / 4;
        let last = (at + length).div_ceil(4).min(WORDS);
        self.ops[first..last].fill(Op::UNDECODED);
        self.ops[last & (WORDS - 1)] = Op::UNDECODED;
    }

    #[inline(never)]
    fn decode(&mut self, index: usize) -> Op {
        let opcode = self.opcode(index);
        let op = decode(opcode, index as u32);
        self.ops[index] = op;
        // Pairs are told by looking at two neighbours, from an even address on.
        let runs_with_last = index & 1 != 0 && pairs(self.opcode(index - 1), opcode);
        self.costs[index] = u8::from(!runs_with_last);
        if matches!(opcode >> 26, 1..=7) || opcode >> 26 == 0 && matches!(opcode & 63, 8 | 9) {
            self.costs[index] += 1;
        }
        // Results of vector instructions take four cycles.
        if is_vector(opcode) && index > 0 {
            let before = self.opcode(index - 1);
            if is_vector(before) {
                let result = before >> 6 & 31;
                if opcode >> 11 & 31 == result || opcode >> 16 & 31 == result {
                    self.costs[index] += 2;
                }
            }
        }
        op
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

    /// Runs until `end` (in the unit of `time`). Returns with the instruction that stopped it
    /// behind it.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    fn run(&mut self, end: u64, count: &mut u64) -> Stop {
        let mut cycles = 0u64;
        let budget = end.saturating_sub(self.time).div_ceil(3);
        let stop = loop {
            if cycles >= budget {
                break Stop::Time;
            }
            let index = self.next as usize & (WORDS - 1);
            let mut op = self.ops[index];
            if op.kind == Kind::Undecoded {
                op = self.decode(index);
            }
            cycles += u64::from(self.costs[index]);
            *count += 1;
            self.next = self.after;
            self.after = (self.next + 1) & 0x3FF;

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
                        self.after = op.imm;
                    }
                };
            }
            macro_rules! address {
                () => {
                    a!().wrapping_add(op.imm)
                };
            }
            // A vector operation with both sources.
            macro_rules! vector {
                (|$x:ident, $y:ident| $value:expr) => {{
                    let $x = self.vector.v[usize::from(op.a & 31)];
                    let $y = spread(&self.vector.v[usize::from(op.b & 31)], op.imm as u8);
                    let result: Lanes = $value;
                    self.vector.v[usize::from(op.c & 31)] = result;
                }};
            }

            match op.kind {
                Kind::Undecoded | Kind::Nop => {}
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
                Kind::Jump => self.after = op.imm,
                Kind::JumpLink => {
                    set!(((self.next + 1) & 0x3FF) * 4);
                    self.after = op.imm;
                }
                Kind::JumpRegister => self.after = a!() >> 2 & 0x3FF,
                Kind::JumpRegisterLink => {
                    let target = a!() >> 2 & 0x3FF;
                    set!(((self.next + 1) & 0x3FF) * 4);
                    self.after = target;
                }
                Kind::BranchEqual => branch!(a!() == b!()),
                Kind::BranchNotEqual => branch!(a!() != b!()),
                Kind::BranchNotPositive => branch!(a!() as i32 <= 0),
                Kind::BranchPositive => branch!(a!() as i32 > 0),
                Kind::BranchNegative | Kind::BranchNotNegative => {
                    let holds = ((a!() as i32) < 0) == (op.kind == Kind::BranchNegative);
                    if op.c == 31 {
                        set!(((self.next + 1) & 0x3FF) * 4);
                    }
                    branch!(holds);
                }
                Kind::Break => break Stop::Broke,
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
                Kind::MoveFromCop0 | Kind::MoveToCop0 => break Stop::Cop0(op),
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
                        self.vector.v[usize::from(op.b & 31)] = std::array::from_fn(|i| {
                            u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]])
                        });
                    } else {
                        self.load_run(op.b, 0, at, 16 - (at & 15));
                    }
                }
                Kind::StoreQuad => {
                    let at = address!();
                    if at & 15 == 0 {
                        let at = at as usize & 0xFF0;
                        let v = &self.vector.v[usize::from(op.b & 31)];
                        let bytes: [u8; 16] =
                            std::array::from_fn(|i| (v[i / 2] >> (8 * (1 - i % 2))) as u8);
                        self.dmem[at..at + 16].copy_from_slice(&bytes);
                    } else {
                        self.store_run(op.b, 0, at, 16 - (at & 15));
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
                Kind::VectorLoad => self.load_vector(op.imm),
                Kind::VectorStore => self.store_vector(op.imm),
                Kind::Vmulf => vector!(|x, y| self.vector.multiply_fractions(&x, &y, false, false)),
                Kind::Vmulu => vector!(|x, y| self.vector.multiply_fractions(&x, &y, false, true)),
                Kind::Vmacf => vector!(|x, y| self.vector.multiply_fractions(&x, &y, true, false)),
                Kind::Vmacu => vector!(|x, y| self.vector.multiply_fractions(&x, &y, true, true)),
                Kind::Vmudl => vector!(|x, y| self.vector.multiply_low(&x, &y, false)),
                Kind::Vmadl => vector!(|x, y| self.vector.multiply_low(&x, &y, true)),
                Kind::Vmudm => vector!(|x, y| self.vector.multiply_mid(&x, &y, false)),
                Kind::Vmadm => vector!(|x, y| self.vector.multiply_mid(&x, &y, true)),
                Kind::Vmudn => vector!(|x, y| self.vector.multiply_mid_low(&x, &y, false)),
                Kind::Vmadn => vector!(|x, y| self.vector.multiply_mid_low(&x, &y, true)),
                Kind::Vmudh => vector!(|x, y| self.vector.multiply_high(&x, &y, false)),
                Kind::Vmadh => vector!(|x, y| self.vector.multiply_high(&x, &y, true)),
                Kind::Vadd => vector!(|x, y| self.vector.add(&x, &y)),
                Kind::Vsub => vector!(|x, y| self.vector.subtract(&x, &y)),
                Kind::Vaddc => vector!(|x, y| self.vector.add_with_carry(&x, &y)),
                Kind::Vsubc => vector!(|x, y| self.vector.subtract_with_carry(&x, &y)),
                Kind::Vsar => {
                    self.vector.v[usize::from(op.c & 31)] =
                        self.vector.accumulator_part(op.imm as u8);
                }
                Kind::Vlt => vector!(|x, y| self.vector.less_than(&x, &y)),
                Kind::Veq => vector!(|x, y| self.vector.equal(&x, &y)),
                Kind::Vne => vector!(|x, y| self.vector.not_equal(&x, &y)),
                Kind::Vge => vector!(|x, y| self.vector.greater_or_equal(&x, &y)),
                Kind::Vcl => vector!(|x, y| self.vector.clip_low(&x, &y)),
                Kind::Vch => vector!(|x, y| self.vector.clip_high(&x, &y)),
                Kind::Vmrg => vector!(|x, y| self.vector.merge(&x, &y)),
                Kind::Vand => vector!(|x, y| self.vector.logic(&x, &y, |x, y| x & y)),
                Kind::Vnand => vector!(|x, y| self.vector.logic(&x, &y, |x, y| !(x & y))),
                Kind::Vor => vector!(|x, y| self.vector.logic(&x, &y, |x, y| x | y)),
                Kind::Vnor => vector!(|x, y| self.vector.logic(&x, &y, |x, y| !(x | y))),
                Kind::Vxor => vector!(|x, y| self.vector.logic(&x, &y, |x, y| x ^ y)),
                Kind::Vnxor => vector!(|x, y| self.vector.logic(&x, &y, |x, y| !(x ^ y))),
                Kind::Divide => self.divide(op),
                Kind::VectorOther => self.vector_other(op),
            }
        };
        self.time += cycles * 3;
        stop
    }

    #[inline(never)]
    fn divide(&mut self, op: Op) {
        let element = (op.imm >> 21 & 15) as u8;
        let source = self.vector.v[usize::from(op.b & 31)];
        let to = usize::from(op.a & 7);
        // Without a lane of its own, part of the target's number is used.
        let from = match element {
            0 | 1 => usize::from(op.a & 7),
            2 | 3 => usize::from(op.a & 6 | element & 1),
            4..=7 => usize::from(op.a & 4 | element & 3),
            _ => usize::from(element & 7),
        };
        let input = source[from];
        let v = &mut self.vector;
        let result = match op.imm & 0x3F {
            // VMOV
            0x33 => input,
            // VRCPH, VRSQH
            0x32 | 0x36 => {
                v.divide_in = input;
                v.divide_long = true;
                v.divide_out
            }
            funct => {
                let is_long = matches!(funct, 0x31 | 0x35) && v.divide_long;
                let whole = if is_long {
                    (u32::from(v.divide_in) << 16 | u32::from(input)) as i32
                } else {
                    i32::from(input as i16)
                };
                let result = self.tables.divide(whole, funct >= 0x34);
                v.divide_long = false;
                v.divide_out = (result >> 16) as u16;
                result as u16
            }
        };
        v.low = spread(&source, element);
        v.v[usize::from(op.c & 31)][to] = result;
    }

    #[inline(never)]
    fn vector_other(&mut self, op: Op) {
        let element = (op.imm >> 21 & 15) as u8;
        let x = self.vector.v[usize::from(op.a & 31)];
        let y = spread(&self.vector.v[usize::from(op.b & 31)], element);
        let v = &mut self.vector;
        let shift = op.a & 1 != 0;
        let result = match op.imm & 0x3F {
            0x02 => v.round(&y, shift, true),
            0x0A => v.round(&y, shift, false),
            0x03 => v.multiply_quantised(&x, &y),
            0x0B => v.go_on_quantised(),
            0x13 => v.absolute(&x, &y),
            0x26 => v.clip_ones(&x, &y),
            _ => {
                // Unused codes leave a sum in the accumulator.
                v.low = std::array::from_fn(|i| x[i].wrapping_add(y[i]));
                [0; 8]
            }
        };
        v.v[usize::from(op.c & 31)] = result;
    }

    /// Copies `count` bytes to a register from byte `first` on, as far as it goes.
    #[inline(never)]
    fn load_run(&mut self, register: u8, first: usize, at: u32, count: u32) {
        for n in 0..(count as usize).min(16 - first) {
            let byte = self.dmem[(at as usize + n) & 0xFFF];
            set_lane_byte(
                &mut self.vector.v[usize::from(register & 31)],
                first + n,
                byte,
            );
        }
    }

    /// Copies `count` bytes from a register, beginning anew at its end.
    #[inline(never)]
    fn store_run(&mut self, register: u8, first: usize, at: u32, count: u32) {
        for n in 0..count as usize {
            let byte = lane_byte(&self.vector.v[usize::from(register & 31)], first + n);
            self.dmem[(at as usize + n) & 0xFFF] = byte;
        }
    }

    #[inline(never)]
    fn load_vector(&mut self, opcode: u32) {
        let base = self.r[(opcode >> 21 & 31) as usize];
        let vt = (opcode >> 16 & 31) as u8;
        let first = (opcode >> 7 & 15) as usize;
        let offset = ((opcode << 25) as i32 >> 25) as u32;
        let at = |scale: u32| base.wrapping_add(offset << scale);
        match opcode >> 11 & 31 {
            kind @ 0..=3 => self.load_run(vt, first, at(kind), 1 << kind),
            4 => {
                let at = at(4);
                self.load_run(vt, first, at, 16 - (at & 15));
            }
            5 => {
                let at = at(4);
                let count = at & 15;
                let first = first + 16 - count as usize;
                if first < 16 {
                    self.load_run(vt, first, at & !15, count);
                }
            }
            kind @ 6..=9 => {
                // Packed: every byte, or every second or fourth, becomes a lane.
                let (scale, step, shift) = match kind {
                    6 => (3, 1, 8),
                    7 => (3, 1, 7),
                    8 => (4, 2, 7),
                    _ => (4, 4, 7),
                };
                let at = at(scale);
                let (line, start) = (at & !7, (at & 7) as usize + 16 - first);
                let byte = |n: usize| {
                    let place = (start + n * step) & 15;
                    u16::from(self.dmem[(line as usize + place) & 0xFFF]) << shift
                };
                let lanes: Lanes = if kind == 9 {
                    // Only half of the lanes are written.
                    let mut lanes = self.vector.v[usize::from(vt)];
                    for (n, lane) in lanes.iter_mut().enumerate().skip(first / 2).take(4) {
                        *lane = byte(n & 3);
                    }
                    lanes
                } else {
                    std::array::from_fn(byte)
                };
                self.vector.v[usize::from(vt)] = lanes;
            }
            11 => {
                // Eight registers get one lane each.
                let at = at(4);
                let line = at & !7;
                let start = first + (at as usize & 8);
                for n in 0..8 {
                    let register = usize::from(vt & !7) | ((first / 2 + n) & 7);
                    for half in 0..2 {
                        let place = (start + n * 2 + half) & 15;
                        let byte = self.dmem[(line as usize + place) & 0xFFF];
                        set_lane_byte(&mut self.vector.v[register], n * 2 + half, byte);
                    }
                }
            }
            _ => {}
        }
    }

    #[inline(never)]
    fn store_vector(&mut self, opcode: u32) {
        let base = self.r[(opcode >> 21 & 31) as usize];
        let vt = (opcode >> 16 & 31) as u8;
        let first = (opcode >> 7 & 15) as usize;
        let offset = ((opcode << 25) as i32 >> 25) as u32;
        let at = |scale: u32| base.wrapping_add(offset << scale);
        match opcode >> 11 & 31 {
            kind @ 0..=3 => self.store_run(vt, first, at(kind), 1 << kind),
            4 => {
                let at = at(4);
                self.store_run(vt, first, at, 16 - (at & 15));
            }
            5 => {
                let at = at(4);
                let count = at & 15;
                self.store_run(vt, first + 16 - count as usize, at & !15, count);
            }
            kind @ (6 | 7) => {
                let at = at(3);
                let v = self.vector.v[usize::from(vt)];
                for n in 0..8 {
                    // The upper eight elements are stored in the other way.
                    let place = (first + n) & 15;
                    let shift = if (place < 8) == (kind == 6) { 8 } else { 7 };
                    self.dmem[(at as usize + n) & 0xFFF] = (v[place & 7] >> shift) as u8;
                }
            }
            8 => {
                let at = at(4);
                let v = self.vector.v[usize::from(vt)];
                let (line, start) = (at & !7, at as usize & 7);
                for n in 0..8 {
                    let place = first + n * 2;
                    let value =
                        u16::from_be_bytes([lane_byte(&v, place), lane_byte(&v, place + 1)]);
                    let to = line as usize + ((start + n * 2) & 15);
                    self.dmem[to & 0xFFF] = (value >> 7) as u8;
                }
            }
            9 => {
                let at = at(4);
                let v = self.vector.v[usize::from(vt)];
                let (line, start) = (at & !7, at as usize & 7);
                // Only some elements give anything sensible.
                let lanes: [usize; 4] = match first {
                    0 | 15 => [0, 1, 2, 3],
                    1 => [6, 7, 4, 5],
                    4 => [1, 2, 3, 0],
                    5 => [7, 4, 5, 6],
                    8 => [4, 5, 6, 7],
                    11 => [3, 0, 1, 2],
                    12 => [5, 6, 7, 4],
                    _ => [8; 4],
                };
                for (n, lane) in lanes.into_iter().enumerate() {
                    let value = v.get(lane).copied().unwrap_or(0);
                    let to = line as usize + ((start + n * 4) & 15);
                    self.dmem[to & 0xFFF] = (value >> 7) as u8;
                }
            }
            10 => {
                let at = at(4);
                let (line, start) = (at & !7, at as usize & 7);
                let v = self.vector.v[usize::from(vt)];
                for n in 0..16 {
                    let to = line as usize + ((start + n) & 15);
                    self.dmem[to & 0xFFF] = lane_byte(&v, first + n);
                }
            }
            11 => {
                let at = at(4);
                let (line, start) = (at & !7, at as usize & 7);
                for n in 0..8 {
                    let register = usize::from(vt & !7) | ((first / 2 + n) & 7);
                    let value = self.vector.v[register][n].to_be_bytes();
                    for (half, byte) in value.into_iter().enumerate() {
                        let to = line as usize + ((start + n * 2 + half) & 15);
                        self.dmem[to & 0xFFF] = byte;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Byte `n` of a register, in the order of the console.
#[inline(always)]
fn lane_byte(v: &Lanes, n: usize) -> u8 {
    let lane = v[n >> 1 & 7];
    if n & 1 == 0 {
        (lane >> 8) as u8
    } else {
        lane as u8
    }
}

#[inline(always)]
fn set_lane_byte(v: &mut Lanes, n: usize, byte: u8) {
    let lane = &mut v[n >> 1 & 7];
    *lane = if n & 1 == 0 {
        *lane & 0x00FF | u16::from(byte) << 8
    } else {
        *lane & 0xFF00 | u16::from(byte)
    };
}

impl Console {
    /// Runs the RSP up to a time of the CPU.
    pub(crate) fn run_rsp_until(&mut self, now: u64) {
        let end = now * 2;
        let mut count = 0;
        while !self.rsp.is_halted() && self.rsp.time < end {
            match self.rsp.run(end, &mut count) {
                Stop::Time => {}
                Stop::Broke => {
                    self.rsp.status |= HALTED | BROKE;
                    if self.rsp.status & INTERRUPT_ON_BREAK != 0 {
                        self.interrupt(interrupt::SP);
                    }
                }
                Stop::Cop0(op) => {
                    let time = self.rsp.time / 2;
                    if op.kind == Kind::MoveToCop0 {
                        let value = self.rsp.r[usize::from(op.b & 31)];
                        if op.a < 8 {
                            self.write_sp(op.a.into(), value, time);
                        } else {
                            self.write_dpc(u32::from(op.a) - 8, value, time);
                        }
                    } else {
                        let value = if op.a < 8 {
                            self.read_sp(op.a.into())
                        } else {
                            self.read_dpc(u32::from(op.a) - 8, time)
                        };
                        self.rsp.r[usize::from(op.c & 63)] = value;
                    }
                }
            }
        }
        self.profile.count_rsp(count);
    }

    pub(crate) fn read_sp(&mut self, register: u32) -> u32 {
        let rsp = &mut self.rsp;
        match register {
            0 => rsp.dma_memory,
            1 => rsp.dma_ram,
            2 | 3 => 0xFF8,
            4 => rsp.status,
            // Copies take no time here: never full, never busy.
            7 => std::mem::replace(&mut rsp.semaphore, true).into(),
            _ => 0,
        }
    }

    pub(crate) fn write_sp(&mut self, register: u32, value: u32, now: u64) {
        match register {
            0 => self.rsp.dma_memory = value & 0x1FF8,
            1 => self.rsp.dma_ram = value & 0x00FF_FFF8,
            2 | 3 => self.copy_rsp_memory(value, register == 2),
            4 => self.write_sp_status(value, now),
            7 => self.rsp.semaphore = false,
            _ => {}
        }
    }

    fn write_sp_status(&mut self, value: u32, now: u64) {
        let was_halted = self.rsp.is_halted();
        let status = &mut self.rsp.status;
        if value & 1 << 2 != 0 {
            *status &= !BROKE;
        }
        // Pairs of bits that switch something off and on; both together do nothing.
        let mut pair = |off: u32, bit: u32| match value >> off & 3 {
            1 => *status &= !bit,
            2 => *status |= bit,
            _ => {}
        };
        pair(0, HALTED);
        pair(5, 1 << 5);
        pair(7, INTERRUPT_ON_BREAK);
        for signal in 0..8 {
            pair(9 + 2 * signal, 1 << (7 + signal));
        }
        match value >> 3 & 3 {
            1 => self.mi_interrupts &= !interrupt::SP,
            2 => self.mi_interrupts |= interrupt::SP,
            _ => {}
        }
        self.next_event = 0;
        if was_halted && !self.rsp.is_halted() {
            self.rsp.time = now * 2;
            self.schedule(crate::console::Event::Rsp, now + 100);
        }
    }

    /// Copies rows between RAM and the memories of the RSP.
    fn copy_rsp_memory(&mut self, value: u32, to_rsp: bool) {
        let row = ((value & 0xFF8) + 8) as usize;
        let rows = (value >> 12 & 0xFF) + 1;
        let skip = (value >> 20 & 0xFF8) as usize;
        let mut ram = self.rsp.dma_ram as usize;
        let bank = self.rsp.dma_memory & 0x1000;
        let mut place = self.rsp.dma_memory as usize & 0xFF8;
        for _ in 0..rows {
            let mut left = row;
            while left > 0 {
                // Up to the end of the memory, where it begins anew.
                let count = left.min(4096 - place);
                let is_there = ram + count <= RAM;
                if is_there && to_rsp {
                    self.before_reading(ram, count);
                } else if is_there {
                    self.before_writing(ram, count);
                }
                let memory = if bank == 0 {
                    &mut self.rsp.dmem
                } else {
                    &mut self.rsp.imem
                };
                let inside = memory[place..place + count]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut();
                if is_there {
                    let outside = &mut self.ram.bytes[ram..ram + count];
                    // The two differ in the order of the bytes in a word.
                    for (inside, outside) in inside.zip(outside.as_chunks_mut::<4>().0) {
                        let (from, to) = if to_rsp {
                            (outside, inside)
                        } else {
                            (inside, outside)
                        };
                        let word = [from[3], from[2], from[1], from[0]];
                        to.copy_from_slice(&word);
                    }
                } else if to_rsp {
                    inside.for_each(|word| word.fill(0));
                }
                if to_rsp && bank != 0 {
                    self.rsp.forget(place, count);
                }
                ram += count;
                place = (place + count) & 0xFFF;
                left -= count;
            }
            ram += skip;
        }
        self.rsp.dma_ram = ram as u32 & 0x00FF_FFF8;
        self.rsp.dma_memory = bank | place as u32;
    }
}

impl StateItem for Rsp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        fields!(codec, self, dmem, imem, r, vector, next, after, status, semaphore);
        fields!(codec, self, dma_memory, dma_ram, time);
        if codec.is_loading() {
            self.next &= 0x3FF;
            self.after &= 0x3FF;
            self.ops.fill(Op::UNDECODED);
        }
    }
}
