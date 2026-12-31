//! One instruction at a time: the reference for translated code, and what that falls back
//! to for rare instructions. Written from the PowerPC 750 manuals.

use crate::console::Console;
use crate::cpu::{msr, vector, EQ, GT, LT, SO};
use crate::float::{
    add, class, divide, inverse_root, multiply, multiply_add, negative_multiply_add, result_of,
    single, store_single, subtract, to_integer,
};

pub struct Op(pub u32);

impl Op {
    pub fn d(&self) -> usize {
        (self.0 >> 21 & 31) as usize
    }
    pub fn a(&self) -> usize {
        (self.0 >> 16 & 31) as usize
    }
    pub fn b(&self) -> usize {
        (self.0 >> 11 & 31) as usize
    }
    pub fn c(&self) -> usize {
        (self.0 >> 6 & 31) as usize
    }
    pub fn rc(&self) -> bool {
        self.0 & 1 != 0
    }
    pub fn oe(&self) -> bool {
        self.0 & 0x400 != 0
    }
    pub fn simm(&self) -> u32 {
        self.0 as i16 as i32 as u32
    }
    pub fn uimm(&self) -> u32 {
        self.0 & 0xFFFF
    }
    /// The special purpose register of `mfspr` and `mtspr`.
    pub fn spr(&self) -> u32 {
        self.0 >> 16 & 31 | (self.0 >> 11 & 31) << 5
    }
    /// The mask of the rotate instructions.
    pub fn mask(&self) -> u32 {
        mask(self.0 >> 6 & 31, self.0 >> 1 & 31)
    }
}

pub fn mask(begin: u32, end: u32) -> u32 {
    let (from, to) = (u32::MAX >> begin, u32::MAX << (31 - end));
    if begin <= end {
        from & to
    } else {
        from | to
    }
}

/// Whether an instruction needs the floating-point unit.
pub fn needs_fpu(op: u32) -> bool {
    match op >> 26 {
        4 | 48..=57 | 59..=61 | 63 => true,
        31 => matches!(
            op >> 1 & 0x3FF,
            535 | 567 | 599 | 631 | 663 | 695 | 727 | 759 | 983
        ),
        _ => false,
    }
}

impl Console {
    #[inline(always)]
    fn ra0(&self, op: &Op) -> u32 {
        if op.a() == 0 {
            0
        } else {
            self.cpu.gpr[op.a()]
        }
    }

    #[inline(always)]
    fn indexed(&self, op: &Op) -> u32 {
        self.ra0(op).wrapping_add(self.cpu.gpr[op.b()])
    }

    #[inline(always)]
    fn put(&mut self, register: usize, value: u32, record: bool) {
        self.cpu.gpr[register] = value;
        if record {
            self.cpu.record(value);
        }
    }

    /// Adds with a carry in, for everything that adds or subtracts.
    #[inline(always)]
    fn add(&mut self, op: &Op, a: u32, b: u32, carry: u32, keep_carry: bool) {
        let wide = u64::from(a) + u64::from(b) + u64::from(carry);
        let sum = wide as u32;
        if keep_carry {
            self.cpu.ca = (wide >> 32) as u8;
        }
        if op.oe() {
            self.overflow((a ^ sum) & (b ^ sum) & 0x8000_0000 != 0);
        }
        self.put(op.d(), sum, op.rc());
    }

    #[inline(always)]
    fn overflow(&mut self, yes: bool) {
        self.cpu.ov = u8::from(yes);
        self.cpu.so |= u8::from(yes);
    }

    /// Runs the instruction at `pc`, which becomes the next one's.
    pub fn execute(&mut self, code: u32) {
        self.step(code);
    }

    /// The same, to be made anew where more is known about the instruction, see `decoded`.
    #[inline(always)]
    pub fn step(&mut self, code: u32) {
        let pc = self.cpu.pc;
        self.cpu.pc = pc.wrapping_add(4);
        if self.cpu.msr & msr::FP == 0 && needs_fpu(code) {
            return self.cpu.interrupt(vector::FP_UNAVAILABLE, pc, 0);
        }
        self.act(code, pc);
    }

    /// What instruction `code` at `pc` does; the program's place is behind it already.
    #[inline(always)]
    pub fn act(&mut self, code: u32, pc: u32) {
        let op = &Op(code);
        match code >> 26 {
            3 => self.trap(op, pc, op.simm()),
            4 => self.paired(op),
            7 => {
                self.cpu.gpr[op.d()] = self.cpu.gpr[op.a()].wrapping_mul(op.simm());
            }
            8 => {
                let (a, imm) = (!self.cpu.gpr[op.a()], op.simm());
                let wide = u64::from(a) + u64::from(imm) + 1;
                self.cpu.ca = (wide >> 32) as u8;
                self.cpu.gpr[op.d()] = wide as u32;
            }
            10 => {
                let (a, b) = (self.cpu.gpr[op.a()], op.uimm());
                self.cpu.compare(op.d() >> 2, &a, &b);
            }
            11 => {
                let (a, b) = (self.cpu.gpr[op.a()] as i32, op.simm() as i32);
                self.cpu.compare(op.d() >> 2, &a, &b);
            }
            12 | 13 => {
                let wide = u64::from(self.cpu.gpr[op.a()]) + u64::from(op.simm());
                self.cpu.ca = (wide >> 32) as u8;
                self.put(op.d(), wide as u32, code >> 26 == 13);
            }
            14 => self.cpu.gpr[op.d()] = self.ra0(op).wrapping_add(op.simm()),
            15 => self.cpu.gpr[op.d()] = self.ra0(op).wrapping_add(op.uimm() << 16),
            16 => {
                if self.branch_taken(op) {
                    let to = (code & 0xFFFC) as i16 as i32 as u32;
                    self.cpu.pc = to.wrapping_add(if code & 2 != 0 { 0 } else { pc });
                }
                self.link(op, pc);
            }
            17 => {
                self.cpu.interrupt(vector::SYSCALL, pc.wrapping_add(4), 0);
            }
            18 => {
                let to = ((code & 0x03FF_FFFC) << 6) as i32 >> 6;
                self.cpu.pc = (to as u32).wrapping_add(if code & 2 != 0 { 0 } else { pc });
                self.link(op, pc);
            }
            19 => self.group19(op, pc),
            20 => {
                let rotated = self.cpu.gpr[op.d()].rotate_left(op.b() as u32);
                let mask = op.mask();
                let value = rotated & mask | self.cpu.gpr[op.a()] & !mask;
                self.put(op.a(), value, op.rc());
            }
            21 => {
                let value = self.cpu.gpr[op.d()].rotate_left(op.b() as u32) & op.mask();
                self.put(op.a(), value, op.rc());
            }
            23 => {
                let count = self.cpu.gpr[op.b()] & 31;
                let value = self.cpu.gpr[op.d()].rotate_left(count) & op.mask();
                self.put(op.a(), value, op.rc());
            }
            24 => self.cpu.gpr[op.a()] = self.cpu.gpr[op.d()] | op.uimm(),
            25 => self.cpu.gpr[op.a()] = self.cpu.gpr[op.d()] | op.uimm() << 16,
            26 => self.cpu.gpr[op.a()] = self.cpu.gpr[op.d()] ^ op.uimm(),
            27 => self.cpu.gpr[op.a()] = self.cpu.gpr[op.d()] ^ op.uimm() << 16,
            28 => self.put(op.a(), self.cpu.gpr[op.d()] & op.uimm(), true),
            29 => self.put(op.a(), self.cpu.gpr[op.d()] & op.uimm() << 16, true),
            31 => self.group31(op, pc),
            // Each on its own, so that nobody has to ask again which one it is.
            32 => self.displaced_access::<32>(op),
            33 => self.displaced_access::<33>(op),
            34 => self.displaced_access::<34>(op),
            35 => self.displaced_access::<35>(op),
            36 => self.displaced_access::<36>(op),
            37 => self.displaced_access::<37>(op),
            38 => self.displaced_access::<38>(op),
            39 => self.displaced_access::<39>(op),
            40 => self.displaced_access::<40>(op),
            41 => self.displaced_access::<41>(op),
            42 => self.displaced_access::<42>(op),
            43 => self.displaced_access::<43>(op),
            44 => self.displaced_access::<44>(op),
            45 => self.displaced_access::<45>(op),
            46 => self.multiple(op, true),
            47 => self.multiple(op, false),
            48 => self.displaced_access::<48>(op),
            49 => self.displaced_access::<49>(op),
            50 => self.displaced_access::<50>(op),
            51 => self.displaced_access::<51>(op),
            52 => self.displaced_access::<52>(op),
            53 => self.displaced_access::<53>(op),
            54 => self.displaced_access::<54>(op),
            55 => self.displaced_access::<55>(op),
            code @ (56 | 57 | 60 | 61) => {
                let offset = ((op.0 << 20) as i32 >> 20) as u32;
                let at = self.ra0(op).wrapping_add(offset);
                if code & 1 != 0 {
                    self.cpu.gpr[op.a()] = at;
                }
                let (one, gqr) = (op.0 & 0x8000 != 0, (op.0 >> 12 & 7) as usize);
                if code < 60 {
                    self.load_quantized(op.d(), at, one, gqr);
                } else {
                    self.store_quantized(op.d(), at, one, gqr);
                }
            }
            59 => self.group59(op),
            63 => self.group63(op),
            _ => self.illegal(pc, code),
        }
    }

    fn illegal(&mut self, pc: u32, code: u32) {
        self.note(|| format!("unknown instruction {code:08X} at {pc:08X}"));
        self.cpu.interrupt(vector::PROGRAM, pc, 0x0008_0000);
    }

    #[inline(always)]
    fn link(&mut self, op: &Op, pc: u32) {
        if op.rc() {
            self.cpu.lr = pc.wrapping_add(4);
        }
    }

    #[inline(always)]
    fn branch_taken(&mut self, op: &Op) -> bool {
        let bo = op.d() as u32;
        let mut taken = true;
        if bo & 4 == 0 {
            self.cpu.ctr = self.cpu.ctr.wrapping_sub(1);
            taken = (self.cpu.ctr == 0) == (bo & 2 != 0);
        }
        taken && (bo & 16 != 0 || self.cpu.cr_bit(op.a() as u32) == (bo & 8 != 0))
    }

    fn trap(&mut self, op: &Op, pc: u32, b: u32) {
        let a = self.cpu.gpr[op.a()];
        let to = op.d();
        let hit = to & 16 != 0 && (a as i32) < b as i32
            || to & 8 != 0 && a as i32 > b as i32
            || to & 4 != 0 && a == b
            || to & 2 != 0 && a < b
            || to & 1 != 0 && a > b;
        if hit {
            self.cpu.interrupt(vector::PROGRAM, pc, 0x0002_0000);
        }
    }

    #[inline(always)]
    fn group19(&mut self, op: &Op, pc: u32) {
        match op.0 >> 1 & 0x3FF {
            0 => self.cpu.cr[op.d() >> 2] = self.cpu.cr[op.a() >> 2],
            16 => {
                let to = self.cpu.lr & !3;
                if self.branch_taken(op) {
                    self.cpu.pc = to;
                }
                self.link(op, pc);
            }
            528 => {
                if self.branch_taken(op) {
                    self.cpu.pc = self.cpu.ctr & !3;
                }
                self.link(op, pc);
            }
            50 => {
                let kept = self.cpu.msr & !(msr::SAVED | 0x0004_0000);
                self.cpu.msr = kept | self.cpu.srr1 & msr::SAVED;
                self.cpu.pc = self.cpu.srr0 & !3;
                self.look_for_interrupts();
            }
            150 => {}
            kind => {
                let a = self.cpu.cr_bit(op.a() as u32);
                let b = self.cpu.cr_bit(op.b() as u32);
                let value = match kind {
                    33 => !(a | b),
                    129 => a & !b,
                    193 => a ^ b,
                    225 => !(a & b),
                    257 => a & b,
                    289 => a == b,
                    417 => a | !b,
                    449 => a | b,
                    _ => return self.illegal(pc, op.0),
                };
                self.cpu.set_cr_bit(op.d() as u32, value);
            }
        }
    }

    #[inline(always)]
    fn displaced_access<const CODE: u32>(&mut self, op: &Op) {
        let at = self.ra0(op).wrapping_add(op.simm());
        self.access(op.d(), at, CODE & !1);
        if CODE & 1 != 0 {
            self.cpu.gpr[op.a()] = at;
        }
    }

    /// `kind` is the primary opcode without its update bit.
    #[inline(always)]
    fn access(&mut self, d: usize, at: u32, kind: u32) {
        match kind {
            32 => self.cpu.gpr[d] = self.read32(at),
            34 => self.cpu.gpr[d] = u32::from(self.read8(at)),
            36 => self.write32(at, self.cpu.gpr[d]),
            38 => self.write8(at, self.cpu.gpr[d] as u8),
            40 => self.cpu.gpr[d] = u32::from(self.read16(at)),
            42 => self.cpu.gpr[d] = self.read16(at) as i16 as i32 as u32,
            44 => self.write16(at, self.cpu.gpr[d] as u16),
            48 => self.cpu.ps[d] = [f64::from(f32::from_bits(self.read32(at))); 2],
            50 => self.cpu.ps[d][0] = f64::from_bits(self.read64(at)),
            52 => self.write32(at, store_single(self.cpu.ps[d][0])),
            _ => self.write64(at, self.cpu.ps[d][0].to_bits()),
        }
    }

    fn multiple(&mut self, op: &Op, load: bool) {
        let mut at = self.ra0(op).wrapping_add(op.simm());
        for register in op.d()..32 {
            if load {
                self.cpu.gpr[register] = self.read32(at);
            } else {
                self.write32(at, self.cpu.gpr[register]);
            }
            at = at.wrapping_add(4);
        }
    }

    fn string(&mut self, op: &Op, mut at: u32, count: u32, load: bool) {
        for i in 0..count {
            let register = (op.d() + i as usize / 4) & 31;
            let shift = 24 - i % 4 * 8;
            if load {
                let old = if i % 4 == 0 {
                    0
                } else {
                    self.cpu.gpr[register]
                };
                self.cpu.gpr[register] = old | u32::from(self.read8(at)) << shift;
            } else {
                self.write8(at, (self.cpu.gpr[register] >> shift) as u8);
            }
            at = at.wrapping_add(1);
        }
    }

    #[inline(always)]
    fn group31(&mut self, op: &Op, pc: u32) {
        let kind = op.0 >> 1 & 0x3FF;
        let (s, a, b) = (
            self.cpu.gpr[op.d()],
            self.cpu.gpr[op.a()],
            self.cpu.gpr[op.b()],
        );
        let carry = u32::from(self.cpu.ca);
        // Arithmetic, with the overflow bit left out of the number.
        match kind & 0x1FF {
            8 => return self.add(op, !a, b, 1, true),
            10 => return self.add(op, a, b, 0, true),
            40 => return self.add(op, !a, b, 1, false),
            104 => return self.add(op, !a, 0, 1, false),
            136 => return self.add(op, !a, b, carry, true),
            138 => return self.add(op, a, b, carry, true),
            200 => return self.add(op, !a, 0, carry, true),
            202 => return self.add(op, a, 0, carry, true),
            232 => return self.add(op, !a, u32::MAX, carry, true),
            234 => return self.add(op, a, u32::MAX, carry, true),
            266 => return self.add(op, a, b, 0, false),
            235 => {
                let wide = i64::from(a as i32) * i64::from(b as i32);
                if op.oe() {
                    self.overflow(i64::from(wide as i32) != wide);
                }
                return self.put(op.d(), wide as u32, op.rc());
            }
            459 => {
                if op.oe() {
                    self.overflow(b == 0);
                }
                return self.put(op.d(), a.checked_div(b).unwrap_or(0), op.rc());
            }
            491 => {
                let result = (a as i32).checked_div(b as i32);
                if op.oe() {
                    self.overflow(result.is_none());
                }
                let value = result.unwrap_or(if (a as i32) < 0 { -1 } else { 0 });
                return self.put(op.d(), value as u32, op.rc());
            }
            _ => {}
        }
        match kind {
            0 => self.cpu.compare(op.d() >> 2, &(a as i32), &(b as i32)),
            32 => self.cpu.compare(op.d() >> 2, &a, &b),
            4 => self.trap(op, pc, b),
            11 => {
                let high = ((u64::from(a) * u64::from(b)) >> 32) as u32;
                self.put(op.d(), high, op.rc());
            }
            75 => {
                let high = ((i64::from(a as i32) * i64::from(b as i32)) >> 32) as u32;
                self.put(op.d(), high, op.rc());
            }
            19 => self.cpu.gpr[op.d()] = self.cpu.cr(),
            20 => {
                let at = self.indexed(op);
                self.cpu.reserved = 1;
                self.cpu.gpr[op.d()] = self.read32(at);
            }
            150 => {
                let at = self.indexed(op);
                let ok = std::mem::take(&mut self.cpu.reserved) != 0;
                if ok {
                    self.write32(at, s);
                }
                self.cpu.cr[0] = self.cpu.so | if ok { EQ } else { 0 };
            }
            24 => {
                let value = if b & 32 != 0 { 0 } else { s << (b & 31) };
                self.put(op.a(), value, op.rc());
            }
            536 => {
                let value = if b & 32 != 0 { 0 } else { s >> (b & 31) };
                self.put(op.a(), value, op.rc());
            }
            792 | 824 => {
                let count = if kind == 824 { op.b() as u32 } else { b & 63 };
                let value = (i64::from(s as i32) >> count) as u32;
                let lost = s & ((1u64 << count.min(32)) - 1) as u32;
                self.cpu.ca = u8::from((s as i32) < 0 && lost != 0);
                self.put(op.a(), value, op.rc());
            }
            26 => self.put(op.a(), s.leading_zeros(), op.rc()),
            28 => self.put(op.a(), s & b, op.rc()),
            60 => self.put(op.a(), s & !b, op.rc()),
            124 => self.put(op.a(), !(s | b), op.rc()),
            284 => self.put(op.a(), !(s ^ b), op.rc()),
            316 => self.put(op.a(), s ^ b, op.rc()),
            412 => self.put(op.a(), s | !b, op.rc()),
            444 => self.put(op.a(), s | b, op.rc()),
            476 => self.put(op.a(), !(s & b), op.rc()),
            922 => self.put(op.a(), s as i16 as i32 as u32, op.rc()),
            954 => self.put(op.a(), s as i8 as i32 as u32, op.rc()),
            83 => self.cpu.gpr[op.d()] = self.cpu.msr,
            146 => {
                self.cpu.msr = s;
                self.look_for_interrupts();
            }
            144 => {
                let fields = op.0 >> 12 & 0xFF;
                for i in 0..8 {
                    if fields >> (7 - i) & 1 != 0 {
                        self.cpu.cr[i] = (s >> (28 - 4 * i) & 15) as u8;
                    }
                }
            }
            512 => {
                self.cpu.cr[op.d() >> 2] = (self.cpu.xer() >> 28) as u8;
                self.cpu.set_xer(u32::from(self.cpu.string_bytes));
            }
            339 => self.cpu.gpr[op.d()] = self.read_spr(op.spr()),
            371 => {
                self.rounds.reached_out = true;
                let time = self.time_base();
                self.cpu.gpr[op.d()] = if op.spr() == 269 {
                    (time >> 32) as u32
                } else {
                    time as u32
                };
            }
            467 => self.write_spr(op.spr(), s),
            210 | 242 => {
                let number = if op.0 >> 1 & 0x3FF == 210 {
                    op.a() & 15
                } else {
                    (b >> 28) as usize
                };
                self.cpu.sr[number] = s;
                self.pages.forget();
            }
            306 => self.pages.forget(),
            595 => self.cpu.gpr[op.d()] = self.cpu.sr[op.a() & 15],
            659 => self.cpu.gpr[op.d()] = self.cpu.sr[(b >> 28) as usize],
            1014 => {
                let at = self.indexed(op) & !31;
                self.clear_line(at);
            }
            982 => {
                let at = self.indexed(op);
                self.forget_code(at & !31, 32);
            }
            // Caches, address translation and the order of accesses.
            54 | 86 | 246 | 278 | 370 | 470 | 566 | 598 | 854 => {}
            533 | 597 | 661 | 725 => {
                let (indexed, immediate) = (self.indexed(op), self.ra0(op));
                let bytes = u32::from(self.cpu.string_bytes);
                let count = if op.b() == 0 { 32 } else { op.b() as u32 };
                match kind {
                    533 => self.string(op, indexed, bytes, true),
                    661 => self.string(op, indexed, bytes, false),
                    597 => self.string(op, immediate, count, true),
                    _ => self.string(op, immediate, count, false),
                }
            }
            534 => self.cpu.gpr[op.d()] = self.read32(self.indexed(op)).swap_bytes(),
            662 => self.write32(self.indexed(op), s.swap_bytes()),
            790 => {
                let value = self.read16(self.indexed(op)).swap_bytes();
                self.cpu.gpr[op.d()] = u32::from(value);
            }
            918 => self.write16(self.indexed(op), (s as u16).swap_bytes()),
            983 => {
                let low = self.cpu.ps[op.d()][0].to_bits() as u32;
                self.write32(self.indexed(op), low);
            }
            310 => self.cpu.gpr[op.d()] = self.read32(self.indexed(op)),
            438 => self.write32(self.indexed(op), s),
            _ if kind & 31 == 23 && kind >> 5 < 24 => {
                let at = self.indexed(op);
                self.access(op.d(), at, (32 + (kind >> 5)) & !1);
                if kind & 32 != 0 {
                    self.cpu.gpr[op.a()] = at;
                }
            }
            _ => self.illegal(pc, op.0),
        }
    }

    #[inline(always)]
    fn compare_floats(&mut self, field: usize, a: f64, b: f64) {
        let result = match a.partial_cmp(&b) {
            Some(std::cmp::Ordering::Less) => LT,
            Some(std::cmp::Ordering::Greater) => GT,
            Some(std::cmp::Ordering::Equal) => EQ,
            None => SO,
        };
        self.cpu.cr[field] = result;
        self.cpu.fpscr = self.cpu.fpscr & !0xF000 | u32::from(result) << 12;
    }

    #[inline(always)]
    fn record_float(&mut self, op: &Op) {
        if op.rc() {
            self.cpu.cr[1] = (self.cpu.fpscr >> 28) as u8;
        }
    }

    #[inline(always)]
    fn group59(&mut self, op: &Op) {
        let ps = &self.cpu.ps;
        let (a, b, c) = (ps[op.a()][0], ps[op.b()][0], ps[op.c()][0]);
        let value = match op.0 >> 1 & 31 {
            18 => divide(a, b),
            20 => subtract(a, b),
            21 => add(a, b),
            24 => divide(1.0, b),
            25 => multiply(a, c),
            28 => multiply_add(a, c, -b),
            29 => multiply_add(a, c, b),
            30 => negative_multiply_add(a, c, -b),
            31 => negative_multiply_add(a, c, b),
            _ => return self.illegal(self.cpu.pc.wrapping_sub(4), op.0),
        };
        self.cpu.ps[op.d()] = [single(value); 2];
        self.record_float(op);
    }

    #[inline(always)]
    fn group63(&mut self, op: &Op) {
        let ps = &self.cpu.ps;
        let (a, b, c) = (ps[op.a()][0], ps[op.b()][0], ps[op.c()][0]);
        let value = match op.0 >> 1 & 31 {
            18 => divide(a, b),
            20 => subtract(a, b),
            21 => add(a, b),
            23 => {
                if a >= 0.0 {
                    c
                } else {
                    b
                }
            }
            25 => multiply(a, c),
            26 => inverse_root(b),
            28 => multiply_add(a, c, -b),
            29 => multiply_add(a, c, b),
            30 => negative_multiply_add(a, c, -b),
            31 => negative_multiply_add(a, c, b),
            _ => return self.group63_long(op, a, b),
        };
        self.cpu.ps[op.d()][0] = value;
        self.record_float(op);
    }

    /// The status register for `mcrfs`. The kind of the last result is found only here, from
    /// the calculation that stands before: few programs ask, and all would pay for keeping it.
    fn status(&self) -> u32 {
        const BACK: u32 = 16;
        let here = self.cpu.pc.wrapping_sub(4);
        for back in 1..=BACK {
            let Some(code) = self.code_at(here.wrapping_sub(4 * back)) else {
                break;
            };
            if let Some((d, single)) = result_of(code) {
                return self.cpu.fpscr & !0x1_F000 | class(self.cpu.ps[d][0], single);
            }
            let compares = code >> 26 == 63 && matches!(code >> 1 & 0x3FF, 0 | 32);
            let goes_away = code >> 26 == 18 || code & 0xFE80_0000 == 0x4E80_0000;
            if compares || goes_away {
                break;
            }
        }
        self.cpu.fpscr
    }

    #[inline(always)]
    fn group63_long(&mut self, op: &Op, a: f64, b: f64) {
        let integer = |value: u32| f64::from_bits(0xFFF8_0000_0000_0000 | u64::from(value));
        let value = match op.0 >> 1 & 0x3FF {
            0 | 32 => return self.compare_floats(op.d() >> 2, a, b),
            12 => {
                self.cpu.ps[op.d()] = [single(b); 2];
                return self.record_float(op);
            }
            14 => integer(to_integer(b, self.cpu.fpscr)),
            15 => integer(to_integer(b, 1)),
            40 => -b,
            72 => b,
            136 => -b.abs(),
            264 => b.abs(),
            583 => f64::from_bits(0xFFF8_0000_0000_0000 | u64::from(self.cpu.fpscr)),
            38 => {
                self.cpu.fpscr |= 0x8000_0000 >> op.d();
                return self.record_float(op);
            }
            70 => {
                self.cpu.fpscr &= !(0x8000_0000 >> op.d());
                return self.record_float(op);
            }
            64 => {
                let shift = 28 - (op.a() as u32 & !3);
                self.cpu.cr[op.d() >> 2] = (self.status() >> shift & 15) as u8;
                return;
            }
            134 => {
                let shift = 28 - (op.d() as u32 & !3);
                let field = (op.b() as u32 >> 1) << shift;
                self.cpu.fpscr = self.cpu.fpscr & !(15 << shift) | field;
                return self.record_float(op);
            }
            711 => {
                let fields = op.0 >> 17 & 0xFF;
                let mask = (0..8)
                    .filter(|i| fields >> i & 1 != 0)
                    .fold(0, |mask, i| mask | 15 << (4 * i));
                self.cpu.fpscr = self.cpu.fpscr & !mask | b.to_bits() as u32 & mask;
                return self.record_float(op);
            }
            _ => return self.illegal(self.cpu.pc.wrapping_sub(4), op.0),
        };
        self.cpu.ps[op.d()][0] = value;
        self.record_float(op);
    }

    #[inline(always)]
    fn paired(&mut self, op: &Op) {
        let ps = &self.cpu.ps;
        let (a, b, c) = (ps[op.a()], ps[op.b()], ps[op.c()]);
        macro_rules! each {
            ($f:expr) => {
                [0, 1].map(|i| single($f(a[i], b[i], c[i])))
            };
        }
        let value = match op.0 >> 1 & 31 {
            10 => [single(add(a[0], b[1])), c[1]],
            11 => [c[0], single(add(a[0], b[1]))],
            12 => [single(multiply(a[0], c[0])), single(multiply(a[1], c[0]))],
            13 => [single(multiply(a[0], c[1])), single(multiply(a[1], c[1]))],
            14 => [
                single(multiply_add(a[0], c[0], b[0])),
                single(multiply_add(a[1], c[0], b[1])),
            ],
            15 => [
                single(multiply_add(a[0], c[1], b[0])),
                single(multiply_add(a[1], c[1], b[1])),
            ],
            18 => each!(|a: f64, b: f64, _| divide(a, b)),
            20 => each!(|a: f64, b: f64, _| subtract(a, b)),
            21 => each!(|a: f64, b: f64, _| add(a, b)),
            23 => {
                let pick = |i: usize| if a[i] >= 0.0 { c[i] } else { b[i] };
                [pick(0), pick(1)]
            }
            24 => each!(|_, b: f64, _| divide(1.0, b)),
            25 => each!(|a: f64, _, c: f64| multiply(a, c)),
            26 => each!(|_, b: f64, _| inverse_root(b)),
            28 => each!(|a: f64, b: f64, c: f64| multiply_add(a, c, -b)),
            29 => each!(|a: f64, b: f64, c: f64| multiply_add(a, c, b)),
            30 => each!(|a: f64, b: f64, c: f64| negative_multiply_add(a, c, -b)),
            31 => each!(|a: f64, b: f64, c: f64| negative_multiply_add(a, c, b)),
            6 | 7 => return self.paired_indexed(op),
            _ => match op.0 >> 1 & 0x3FF {
                0 | 32 => return self.compare_floats(op.d() >> 2, a[0], b[0]),
                64 | 96 => return self.compare_floats(op.d() >> 2, a[1], b[1]),
                40 => [-b[0], -b[1]],
                72 => b,
                136 => [-b[0].abs(), -b[1].abs()],
                264 => [b[0].abs(), b[1].abs()],
                528 => [a[0], b[0]],
                560 => [a[0], b[1]],
                592 => [a[1], b[0]],
                624 => [a[1], b[1]],
                1014 => {
                    let at = self.indexed(op) & !31;
                    for i in 0..8 {
                        self.write32(at + i * 4, 0);
                    }
                    return;
                }
                _ => return self.illegal(self.cpu.pc.wrapping_sub(4), op.0),
            },
        };
        self.cpu.ps[op.d()] = value;
        self.record_float(op);
    }

    #[inline(always)]
    fn paired_indexed(&mut self, op: &Op) {
        let at = self.indexed(op);
        let (one, gqr) = (op.0 & 0x400 != 0, (op.0 >> 7 & 7) as usize);
        if op.0 & 2 == 0 {
            self.load_quantized(op.d(), at, one, gqr);
        } else {
            self.store_quantized(op.d(), at, one, gqr);
        }
        if op.0 & 0x40 != 0 {
            self.cpu.gpr[op.a()] = at;
        }
    }
}
