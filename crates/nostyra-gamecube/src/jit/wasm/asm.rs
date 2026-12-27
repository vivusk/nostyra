//! Writes WebAssembly instructions, and modules made of them.

/// The number of a local variable.
pub type Local = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    I32 = 0x7F,
    I64 = 0x7E,
    F64 = 0x7C,
    V128 = 0x7B,
}

/// Instructions of one byte.
pub mod op {
    pub const ELSE: u8 = 0x05;
    pub const RETURN: u8 = 0x0F;
    pub const DROP: u8 = 0x1A;
    pub const SELECT: u8 = 0x1B;
    pub const I32_EQZ: u8 = 0x45;
    pub const I32_EQ: u8 = 0x46;
    pub const I32_NE: u8 = 0x47;
    pub const I32_LT_S: u8 = 0x48;
    pub const I32_LT_U: u8 = 0x49;
    pub const I32_GT_S: u8 = 0x4A;
    pub const I32_GT_U: u8 = 0x4B;
    pub const I32_GE_S: u8 = 0x4E;
    pub const I32_GE_U: u8 = 0x4F;
    pub const I64_EQZ: u8 = 0x50;
    pub const I64_NE: u8 = 0x52;
    pub const I64_LT_S: u8 = 0x53;
    pub const I64_GT_S: u8 = 0x55;
    pub const I64_GT_U: u8 = 0x56;
    pub const I64_GE_U: u8 = 0x5A;
    pub const F64_EQ: u8 = 0x61;
    pub const F64_NE: u8 = 0x62;
    pub const F64_LT: u8 = 0x63;
    pub const F64_GT: u8 = 0x64;
    pub const F64_GE: u8 = 0x66;
    pub const I32_CLZ: u8 = 0x67;
    pub const I32_ADD: u8 = 0x6A;
    pub const I32_SUB: u8 = 0x6B;
    pub const I32_MUL: u8 = 0x6C;
    pub const I32_DIV_S: u8 = 0x6D;
    pub const I32_DIV_U: u8 = 0x6E;
    pub const I32_AND: u8 = 0x71;
    pub const I32_OR: u8 = 0x72;
    pub const I32_XOR: u8 = 0x73;
    pub const I32_SHL: u8 = 0x74;
    pub const I32_SHR_S: u8 = 0x75;
    pub const I32_SHR_U: u8 = 0x76;
    pub const I32_ROTL: u8 = 0x77;
    pub const I32_ROTR: u8 = 0x78;
    pub const I64_ADD: u8 = 0x7C;
    pub const I64_SUB: u8 = 0x7D;
    pub const I64_MUL: u8 = 0x7E;
    pub const I64_AND: u8 = 0x83;
    pub const I64_OR: u8 = 0x84;
    pub const I64_XOR: u8 = 0x85;
    pub const I64_SHL: u8 = 0x86;
    pub const I64_SHR_S: u8 = 0x87;
    pub const I64_SHR_U: u8 = 0x88;
    pub const F64_NEG: u8 = 0x9A;
    pub const F64_SQRT: u8 = 0x9F;
    pub const F64_ADD: u8 = 0xA0;
    pub const F64_SUB: u8 = 0xA1;
    pub const F64_MUL: u8 = 0xA2;
    pub const F64_DIV: u8 = 0xA3;
    pub const I32_WRAP: u8 = 0xA7;
    pub const I64_EXTEND_S: u8 = 0xAC;
    pub const I64_EXTEND_U: u8 = 0xAD;
    pub const F32_DEMOTE: u8 = 0xB6;
    pub const F64_PROMOTE: u8 = 0xBB;
    pub const F64_OF_I64: u8 = 0xBF;
    pub const I32_EXTEND8: u8 = 0xC0;
    pub const I32_EXTEND16: u8 = 0xC1;
}

/// Instructions on vectors.
pub mod simd {
    pub const I16X8_SPLAT: u32 = 0x10;
    pub const I32X4_SPLAT: u32 = 0x11;
    pub const I64X2_SPLAT: u32 = 0x12;
    pub const F32X4_SPLAT: u32 = 0x13;
    pub const F64X2_SPLAT: u32 = 0x14;
    pub const F64X2_NE: u32 = 0x48;
    pub const F64X2_GE: u32 = 0x4C;
    pub const OR: u32 = 0x50;
    pub const BITSELECT: u32 = 0x52;
    pub const ANY_TRUE: u32 = 0x53;
    pub const F32X4_DEMOTE: u32 = 0x5E;
    pub const F64X2_PROMOTE: u32 = 0x5F;
    pub const I8X16_NARROW_S: u32 = 0x65;
    pub const I8X16_NARROW_U: u32 = 0x66;
    pub const I16X8_NARROW_S: u32 = 0x85;
    pub const I16X8_NARROW_U: u32 = 0x86;
    pub const I16X8_EXTEND_S: u32 = 0x87;
    pub const I16X8_EXTEND_U: u32 = 0x89;
    pub const I32X4_EXTEND_S: u32 = 0xA7;
    pub const I32X4_EXTEND_U: u32 = 0xA9;
    pub const F32X4_MUL: u32 = 0xE6;
    pub const F64X2_ABS: u32 = 0xEC;
    pub const F64X2_NEG: u32 = 0xED;
    pub const F64X2_SQRT: u32 = 0xEF;
    pub const F64X2_ADD: u32 = 0xF0;
    pub const F64X2_SUB: u32 = 0xF1;
    pub const F64X2_MUL: u32 = 0xF2;
    pub const F64X2_DIV: u32 = 0xF3;
    pub const I32X4_TRUNC_S: u32 = 0xF8;
    pub const F32X4_CONVERT_S: u32 = 0xFA;
    // With a lane.
    pub const I32X4_EXTRACT: u32 = 0x1B;
    pub const I64X2_EXTRACT: u32 = 0x1D;
    pub const F64X2_EXTRACT: u32 = 0x21;
    pub const F64X2_REPLACE: u32 = 0x22;
}

/// Loads and stores, with a constant that is added to the address.
#[derive(Clone, Copy)]
pub enum Access {
    I32Load,
    I32Load8,
    I32Load16,
    I32Store,
    I32Store8,
    I32Store16,
    I64Load,
    I64Store,
    V128Load,
    V128Store,
    /// The same 32 bits in all lanes.
    Splat32,
    /// The same 64 bits in both lanes.
    Splat64,
}

impl Access {
    /// The bytes of the instruction, and what alignment it promises, as a power of 2.
    fn code(self, near: bool) -> (&'static [u8], u8) {
        let (code, own): (&[u8], u8) = match self {
            Self::I32Load => (&[0x28], 2),
            Self::I32Load8 => (&[0x2D], 0),
            Self::I32Load16 => (&[0x2F], 1),
            Self::I32Store => (&[0x36], 2),
            Self::I32Store8 => (&[0x3A], 0),
            Self::I32Store16 => (&[0x3B], 1),
            Self::I64Load => (&[0x29], 3),
            Self::I64Store => (&[0x37], 3),
            Self::V128Load => (&[0xFD, 0x00], 4),
            Self::V128Store => (&[0xFD, 0x0B], 4),
            Self::Splat32 => (&[0xFD, 0x09], 2),
            Self::Splat64 => (&[0xFD, 0x0A], 3),
        };
        (code, if near { own } else { 0 })
    }
}

/// Whether the way into an `if` is the usual one.
#[derive(Clone, Copy, PartialEq)]
pub enum Hint {
    None,
    Seldom,
    Often,
}

fn unsigned(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = value as u8 & 0x7F;
        value >>= 7;
        if value == 0 {
            return out.push(byte);
        }
        out.push(byte | 0x80);
    }
}

fn signed(out: &mut Vec<u8>, mut value: i64) {
    loop {
        let byte = value as u8 & 0x7F;
        value >>= 7;
        if value == 0 && byte & 0x40 == 0 || value == -1 && byte & 0x40 != 0 {
            return out.push(byte);
        }
        out.push(byte | 0x80);
    }
}

/// The code of one function.
#[derive(Default)]
pub struct Asm {
    code: Vec<u8>,
    /// Local variables after the parameters.
    locals: Vec<Kind>,
    /// Open `if`s, `block`s and `loop`s.
    pub depth: u32,
    hints: Vec<(usize, bool)>,
}

/// The parameters of a block's function: the processor's state, the cycles left, and the
/// program counter.
pub const CPU: Local = 0;
pub const SLICE: Local = 1;
pub const PC: Local = 2;
const PARAMETERS: u32 = 3;

/// Types of functions.
const BLOCK: u8 = 0;
const CALL: u8 = 1;

/// Tables of functions: the core's, and that of translated code.
const CORE_TABLE: u8 = 0;
const OWN_TABLE: u8 = 1;

impl Asm {
    pub fn local(&mut self, kind: Kind) -> Local {
        self.locals.push(kind);
        PARAMETERS + self.locals.len() as u32 - 1
    }

    pub fn op(&mut self, code: u8) {
        self.code.push(code);
    }

    pub fn ops(&mut self, codes: &[u8]) {
        self.code.extend_from_slice(codes);
    }

    pub fn simd(&mut self, code: u32) {
        self.code.push(0xFD);
        unsigned(&mut self.code, u64::from(code));
    }

    pub fn lane(&mut self, code: u32, lane: u8) {
        self.simd(code);
        self.code.push(lane);
    }

    /// Picks 16 bytes out of two vectors.
    pub fn shuffle(&mut self, bytes: [u8; 16]) {
        self.ops(&[0xFD, 0x0D]);
        self.ops(&bytes);
    }

    pub fn get(&mut self, local: Local) {
        self.with_number(0x20, local);
    }

    pub fn set(&mut self, local: Local) {
        self.with_number(0x21, local);
    }

    /// Like `set`, and the value stays.
    pub fn tee(&mut self, local: Local) {
        self.with_number(0x22, local);
    }

    fn with_number(&mut self, code: u8, number: u32) {
        self.code.push(code);
        unsigned(&mut self.code, u64::from(number));
    }

    pub fn i32(&mut self, value: u32) {
        self.code.push(0x41);
        signed(&mut self.code, i64::from(value as i32));
    }

    pub fn i64(&mut self, value: u64) {
        self.code.push(0x42);
        signed(&mut self.code, value as i64);
    }

    pub fn f64(&mut self, value: f64) {
        self.code.push(0x44);
        self.ops(&value.to_bits().to_le_bytes());
    }

    pub fn v128(&mut self, value: [f64; 2]) {
        self.ops(&[0xFD, 0x0C]);
        for value in value {
            self.ops(&value.to_bits().to_le_bytes());
        }
    }

    pub fn f32x4(&mut self, value: f32) {
        self.code.push(0x43);
        self.ops(&value.to_bits().to_le_bytes());
        self.simd(simd::F32X4_SPLAT);
    }

    /// The result of `binary` with a constant.
    pub fn with(&mut self, value: u32, binary: u8) {
        self.i32(value);
        self.op(binary);
    }

    /// Integers of 32 bits from doubles without a trap: 0 for what is no number.
    pub fn trunc(&mut self) {
        self.ops(&[0xFC, 2]);
    }

    /// `near` if the place is aligned.
    pub fn access(&mut self, what: Access, offset: u32, near: bool) {
        let (code, align) = what.code(near);
        self.ops(code);
        self.code.push(align);
        unsigned(&mut self.code, u64::from(offset));
    }

    /// Stores the first `1 << size` bytes of the vector on the stack.
    pub fn store_lane(&mut self, size: u32, offset: u32) {
        self.simd(0x58 + size);
        self.code.push(0);
        unsigned(&mut self.code, u64::from(offset));
        self.code.push(0);
    }

    /// Opens an `if`; it gives a value of `result`.
    pub fn if_(&mut self, hint: Hint, result: Option<Kind>) {
        if hint != Hint::None {
            self.hints.push((self.code.len(), hint == Hint::Often));
        }
        self.open(0x04, result);
    }

    pub fn loop_(&mut self) {
        self.open(0x03, None);
    }

    fn open(&mut self, code: u8, result: Option<Kind>) {
        self.depth += 1;
        self.ops(&[code, result.map_or(0x40, |kind| kind as u8)]);
    }

    pub fn else_(&mut self) {
        self.op(op::ELSE);
    }

    pub fn end(&mut self) {
        self.depth -= 1;
        self.code.push(0x0B);
    }

    /// Goes to the end of what was opened when `depth` was this, or to a loop's start.
    pub fn br(&mut self, depth: u32) {
        self.with_number(0x0C, self.depth - depth);
    }

    /// The same if the number on the stack is not 0.
    pub fn br_if(&mut self, depth: u32) {
        self.with_number(0x0D, self.depth - depth);
    }

    /// Ends this function by calling one of the same module.
    pub fn go(&mut self, function: u32) {
        self.with_number(0x12, function);
    }

    /// Ends this function by calling the block with the number on the stack.
    pub fn go_indirect(&mut self) {
        self.ops(&[0x13, BLOCK, OWN_TABLE]);
    }

    /// Calls a function of the core by its number.
    pub fn call(&mut self, function: u32) {
        self.i32(function);
        self.ops(&[0x11, CALL, CORE_TABLE]);
    }

    fn call_block(&mut self) {
        self.ops(&[0x11, BLOCK, OWN_TABLE]);
    }

    /// The function's body, with its hints as places from the body's start.
    fn body(&self) -> (Vec<u8>, Vec<(usize, bool)>) {
        let mut out = Vec::with_capacity(self.code.len() + 64);
        let groups: Vec<_> = self.locals.chunk_by(|a, b| a == b).collect();
        unsigned(&mut out, groups.len() as u64);
        for group in groups {
            unsigned(&mut out, group.len() as u64);
            out.push(group[0] as u8);
        }
        let start = out.len();
        out.extend_from_slice(&self.code);
        out.push(0x0B);
        let hints = self.hints.iter().map(|(at, often)| (at + start, *often));
        (out, hints.collect())
    }
}

fn name(out: &mut Vec<u8>, name: &str) {
    unsigned(out, name.len() as u64);
    out.extend_from_slice(name.as_bytes());
}

fn section(out: &mut Vec<u8>, number: u8, content: &[u8]) {
    out.push(number);
    unsigned(out, content.len() as u64);
    out.extend_from_slice(content);
}

/// A module with these functions, which go into the table of translated code from `base`
/// on. The first one may be exported as `enter`.
pub fn module(functions: &[Asm], base: u32, export: bool) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let mut part = vec![2];
    // A block, and a call of the core: the console, a number and a value.
    part.extend([0x60, 3, 0x7F, 0x7F, 0x7F, 1, 0x7F]);
    part.extend([0x60, 3, 0x7F, 0x7F, 0x7E, 1, 0x7E]);
    section(&mut out, 1, &part);

    part = vec![3];
    for (what, kind) in [
        ("memory", &[0x02, 0x00, 0x01][..]),
        ("core", &[0x01, 0x70, 0x00, 0x00][..]),
        ("own", &[0x01, 0x70, 0x00, 0x00][..]),
    ] {
        name(&mut part, "jit");
        name(&mut part, what);
        part.extend_from_slice(kind);
    }
    section(&mut out, 2, &part);

    part.clear();
    unsigned(&mut part, functions.len() as u64);
    part.extend(functions.iter().map(|_| BLOCK));
    section(&mut out, 3, &part);

    let mut listed = functions.len();
    if export {
        part = vec![1];
        name(&mut part, "enter");
        part.extend([0, 0]);
        section(&mut out, 7, &part);
        listed -= 1;
    }

    // The functions' places in the table; without `enter`.
    part = vec![1, 2, OWN_TABLE, 0x41];
    signed(&mut part, i64::from(base));
    part.extend([0x0B, 0]);
    unsigned(&mut part, listed as u64);
    for i in functions.len() - listed..functions.len() {
        unsigned(&mut part, i as u64);
    }
    section(&mut out, 9, &part);

    let bodies: Vec<_> = functions.iter().map(Asm::body).collect();
    part.clear();
    name(&mut part, "metadata.code.branch_hint");
    let hinted = bodies.iter().filter(|body| !body.1.is_empty()).count();
    unsigned(&mut part, hinted as u64);
    for (i, (_, hints)) in bodies.iter().enumerate() {
        if hints.is_empty() {
            continue;
        }
        unsigned(&mut part, i as u64);
        unsigned(&mut part, hints.len() as u64);
        for (at, often) in hints {
            unsigned(&mut part, *at as u64);
            part.extend([1, u8::from(*often)]);
        }
    }
    section(&mut out, 0, &part);

    part.clear();
    unsigned(&mut part, bodies.len() as u64);
    for (body, _) in &bodies {
        unsigned(&mut part, body.len() as u64);
        part.extend_from_slice(body);
    }
    section(&mut out, 10, &part);
    out
}

/// The module that every table begins with: `enter`, which runs the block with the number
/// in place of the program counter, and `nothing` at 0, what a block goes to that does not
/// exist.
pub fn stubs(nothing: Asm) -> Vec<u8> {
    let mut enter = Asm::default();
    for local in [CPU, SLICE, PC, PC] {
        enter.get(local);
    }
    enter.call_block();
    module(&[enter, nothing], 0, true)
}
