//! Writes functions of WebAssembly, and modules made of them. Grown out of the GameCube
//! core's.

/// The number of a local variable.
pub type Local = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    I32 = 0x7F,
    I64 = 0x7E,
    F32 = 0x7D,
    V128 = 0x7B,
}

/// Every function of translated code takes two numbers: the console and the cycles left,
/// or a vector unit's registers and the state of its pipelines.
const PARAMETERS: u32 = 2;

/// Types of functions: a block, and a call of the core.
const BLOCK: u8 = 0;
const CALL: u8 = 1;

/// Tables of functions: the core's, and that of translated code.
const CORE_TABLE: u8 = 0;
const OWN_TABLE: u8 = 1;

/// A place in the code where branches from before it arrive.
#[derive(Clone, Copy)]
struct Label {
    /// Where the way to it may begin: no values are on the stack there.
    start: usize,
    land: usize,
}

#[derive(Clone, Copy)]
enum What {
    /// A branch to a label, if the number on the stack is not 0 or in any case.
    BranchIf(usize),
    Branch(usize),
    /// Registers that functions keep in locals go to memory; see `Function::finish`.
    Save,
}

/// The code of a function on its way.
#[derive(Default)]
pub struct Writer {
    code: Vec<u8>,
    locals: Vec<Kind>,
    labels: Vec<Label>,
    marks: Vec<(usize, What)>,
}

/// A function that is done: its locals and its code.
pub struct Function {
    locals: Vec<Kind>,
    code: Vec<u8>,
}

pub fn unsigned(out: &mut Vec<u8>, mut value: u64) {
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

impl Writer {
    pub fn here(&self) -> usize {
        self.code.len()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.code
    }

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
        unsigned(&mut self.code, code.into());
    }

    pub fn lane(&mut self, code: u32, lane: u32) {
        self.simd(code);
        self.code.push(lane as u8);
    }

    /// Picks 16 bytes out of two vectors.
    pub fn shuffle(&mut self, bytes: [u8; 16]) {
        self.simd(0x0D);
        self.ops(&bytes);
    }

    pub fn vector(&mut self, words: [u32; 4]) {
        self.simd(0x0C);
        for word in words {
            self.ops(&word.to_le_bytes());
        }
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
        unsigned(&mut self.code, number.into());
    }

    pub fn i32(&mut self, value: u32) {
        self.code.push(0x41);
        signed(&mut self.code, i64::from(value as i32));
    }

    pub fn i64(&mut self, value: u64) {
        self.code.push(0x42);
        signed(&mut self.code, value as i64);
    }

    /// A load or a store, with a constant that is added to the address. `align` is what
    /// is likely, as a power of two.
    pub fn access(&mut self, code: u8, align: u8, offset: u32) {
        self.ops(&[code, align]);
        unsigned(&mut self.code, offset.into());
    }

    pub fn access_vector(&mut self, code: u32, align: u8, offset: u32) {
        self.simd(code);
        self.code.push(align);
        unsigned(&mut self.code, offset.into());
    }

    /// Ends this function by calling one of the same module.
    pub fn go(&mut self, function: u32) {
        self.with_number(0x12, function);
    }

    /// Ends this function by calling the one with the number on the stack.
    pub fn go_indirect(&mut self) {
        self.ops(&[0x13, BLOCK, OWN_TABLE]);
    }

    /// Calls a function of the core by the number on the stack.
    pub fn call_core(&mut self) {
        self.ops(&[0x11, CALL, CORE_TABLE]);
    }

    fn call_block(&mut self) {
        self.ops(&[0x11, BLOCK, OWN_TABLE]);
    }

    // ---- branches, all of them forward ----

    /// A branch if the number on the stack is not 0; `start` is where the code for that
    /// number began.
    pub fn branch_if(&mut self, start: usize) -> usize {
        self.labels.push(Label { start, land: 0 });
        let label = self.labels.len() - 1;
        self.mark(What::BranchIf(label));
        label
    }

    pub fn branch(&mut self) -> usize {
        let start = self.here();
        self.labels.push(Label { start, land: 0 });
        let label = self.labels.len() - 1;
        self.mark(What::Branch(label));
        label
    }

    /// The byte after it, which does nothing, keeps what arrives behind a branch apart from
    /// the branch.
    fn mark(&mut self, what: What) {
        self.marks.push((self.here(), what));
        self.op(0x01);
    }

    /// The branch arrives here.
    pub fn land(&mut self, label: usize) {
        self.labels[label].land = self.here();
    }

    pub fn save(&mut self) {
        self.marks.push((self.here(), What::Save));
    }

    /// Puts everything together: `first` before the code, and `save` wherever registers
    /// have to go to memory.
    pub fn finish(mut self, first: &[u8], save: &[u8]) -> Function {
        self.nest();
        // At a place, what is open ends before something else begins, and of what begins
        // together, that which ends last begins first.
        let mut order: Vec<usize> = (0..self.labels.len()).collect();
        order.sort_by_key(|i| {
            let label = self.labels[*i];
            (label.start, std::cmp::Reverse(label.land))
        });
        let mut begins = order.into_iter().peekable();
        let mut marks = self.marks.iter().peekable();
        let mut open: Vec<usize> = Vec::new();
        let mut out = first.to_vec();
        let mut done = 0;
        loop {
            let place = [
                begins.peek().map(|i| self.labels[*i].start),
                marks.peek().map(|(at, _)| *at),
                open.last().map(|i| self.labels[*i].land),
            ];
            let Some(place) = place.into_iter().flatten().min() else {
                break;
            };
            out.extend_from_slice(&self.code[done..place]);
            done = place;
            while open.last().is_some_and(|i| self.labels[*i].land == place) {
                open.pop();
                out.push(0x0B);
            }
            while let Some(i) = begins.next_if(|i| self.labels[*i].start == place) {
                open.push(i);
                out.extend([0x02, 0x40]);
            }
            while let Some((_, what)) = marks.next_if(|(at, _)| *at == place) {
                let (code, label) = match what {
                    What::BranchIf(label) => (0x0D, label),
                    What::Branch(label) => (0x0C, label),
                    What::Save => {
                        out.extend_from_slice(save);
                        continue;
                    }
                };
                let depth = open.iter().rev().position(|i| i == label).unwrap_or(0);
                out.push(code);
                unsigned(&mut out, depth as u64);
            }
        }
        out.extend_from_slice(&self.code[done..]);
        // Every way out is somewhere before this.
        out.extend([0x00, 0x0B]);
        Function {
            locals: self.locals,
            code: out,
        }
    }

    /// Lets every way to a label begin so early that no two of them cross.
    fn nest(&mut self) {
        let mut order: Vec<usize> = (0..self.labels.len()).collect();
        order.sort_by_key(|i| self.labels[*i].land);
        for (n, &i) in order.iter().enumerate() {
            loop {
                let own = self.labels[i];
                let crossed = order[..n]
                    .iter()
                    .map(|j| self.labels[*j])
                    .filter(|l| l.land > own.start && l.start < own.start)
                    .map(|l| l.start)
                    .min();
                match crossed {
                    Some(start) => self.labels[i].start = start,
                    None => break,
                }
            }
        }
    }
}

impl Function {
    fn body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.code.len() + 64);
        let groups: Vec<_> = self.locals.chunk_by(|a, b| a == b).collect();
        unsigned(&mut out, groups.len() as u64);
        for group in groups {
            unsigned(&mut out, group.len() as u64);
            out.push(group[0] as u8);
        }
        out.extend_from_slice(&self.code);
        out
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
/// on. The first one may be exported as `enter`, and is in no table then.
pub fn module(functions: &[Function], base: u32, export: bool) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let mut part = vec![2];
    // A block, and a call of the core, which has the same type as `enter`.
    part.extend([0x60, 2, 0x7F, 0x7F, 1, 0x7E]);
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
    let kind = |i: usize| if export && i == 0 { CALL } else { BLOCK };
    part.extend((0..functions.len()).map(kind));
    section(&mut out, 3, &part);

    let mut listed = functions.len();
    if export {
        part = vec![1];
        name(&mut part, "enter");
        part.extend([0, 0]);
        section(&mut out, 7, &part);
        listed -= 1;
    }

    // The functions' places in the table.
    part = vec![1, 2, OWN_TABLE, 0x41];
    signed(&mut part, i64::from(base));
    part.extend([0x0B, 0]);
    unsigned(&mut part, listed as u64);
    for i in functions.len() - listed..functions.len() {
        unsigned(&mut part, i as u64);
    }
    section(&mut out, 9, &part);

    part.clear();
    unsigned(&mut part, functions.len() as u64);
    for body in functions.iter().map(Function::body) {
        unsigned(&mut part, body.len() as u64);
        part.extend_from_slice(&body);
    }
    section(&mut out, 10, &part);
    out
}

/// The module that every table begins with: `enter`, which runs the block whose number is
/// its third argument, and `nothing` at 0, where a jump to a block arrives that does not
/// exist.
pub fn stubs(nothing: Function) -> Vec<u8> {
    let mut enter = Writer::default();
    enter.get(0);
    enter.get(1);
    enter.get(2);
    enter.op(0xA7);
    enter.call_block();
    enter.op(0x0F);
    module(&[enter.finish(&[], &[]), nothing], 0, true)
}
