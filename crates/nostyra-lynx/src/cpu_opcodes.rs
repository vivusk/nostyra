//! One instruction: the opcode table of the 65C02 with Rockwell's bit instructions, which
//! the Lynx II has. Opcodes without a meaning are NOPs of several lengths.

use crate::bus::Bus;
use crate::cpu::{Cpu, BREAK, CYCLE, UNUSED};

/// What the instruction does with a place reached by indexing: loads save a cycle if the
/// index does not carry into the high byte, everything else always takes it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Load,
    Other,
}

/// Where the operand is and when the access to it begins.
type Place = (u16, i64);

impl Cpu {
    #[inline(always)]
    fn index(base: u16, index: u8, clock: i64, usage: Use) -> Place {
        let address = base.wrapping_add(index.into());
        let carried = (address ^ base) & 0xFF00 != 0;
        let extra = usage == Use::Other || carried;
        (address, clock + if extra { CYCLE } else { 0 })
    }

    #[inline(always)]
    fn pointer(bus: &Bus, at: u8) -> u16 {
        let high = at.wrapping_add(1);
        u16::from_le_bytes([bus.read_ram(at.into()), bus.read_ram(high.into())])
    }

    #[inline(always)]
    fn jump(&mut self, bus: &mut Bus, target: u16, clock: i64) -> i64 {
        let back = target <= self.pc;
        self.pc = target;
        if back && !bus.loop_works(self.pc) {
            bus.did_nothing(*self, clock)
        } else {
            clock
        }
    }

    /// The branch after its last byte, which is at `pc - 1` and `clock`.
    #[inline(always)]
    fn branch(&mut self, bus: &mut Bus, distance: u8, taken: bool, clock: i64) -> i64 {
        self.open = !taken | (distance == 0);
        if !taken {
            return clock;
        }
        let next = self.pc;
        self.pc = next.wrapping_add_signed((distance as i8).into());
        let crossed = (self.pc ^ next) & 0xFF00 != 0;
        let clock = clock + if crossed { 2 * CYCLE } else { CYCLE };
        if distance >= 0x80 && !bus.loop_works(self.pc) {
            bus.did_nothing(*self, clock)
        } else {
            clock
        }
    }

    /// Runs one instruction and returns the clock at its end.
    #[inline(always)]
    pub(crate) fn step<const PAGED: bool>(&mut self, bus: &mut Bus, clock: i64) -> i64 {
        let code = bus.code(self.pc);
        let byte = (code >> 8) as u8;
        let word = (code >> 8) as u16;

        // Reads the instruction itself: `$bytes` long.
        macro_rules! fetch {
            ($bytes:literal, open: $open:expr) => {{
                let clock = clock + self.fetch::<$bytes>(PAGED);
                self.pc = self.pc.wrapping_add($bytes);
                self.open = $open;
                clock
            }};
        }
        // The operand's place for each addressing mode.
        macro_rules! place {
            (zp, $usage:expr) => {
                (u16::from(byte), fetch!(2, open: false))
            };
            (zpx, $usage:expr) => {
                (byte.wrapping_add(self.x).into(), fetch!(2, open: false) + CYCLE)
            };
            (zpy, $usage:expr) => {
                (byte.wrapping_add(self.y).into(), fetch!(2, open: false) + CYCLE)
            };
            (abs, $usage:expr) => {
                (word, fetch!(3, open: false))
            };
            (abx, $usage:expr) => {{
                let clock = fetch!(3, open: false);
                Self::index(word, self.x, clock, $usage)
            }};
            (aby, $usage:expr) => {{
                let clock = fetch!(3, open: false);
                Self::index(word, self.y, clock, $usage)
            }};
            (izp, $usage:expr) => {{
                let clock = fetch!(2, open: false);
                (Self::pointer(bus, byte), clock + 2 * CYCLE)
            }};
            (izx, $usage:expr) => {{
                let clock = fetch!(2, open: false);
                (Self::pointer(bus, byte.wrapping_add(self.x)), clock + 3 * CYCLE)
            }};
            (izy, $usage:expr) => {{
                let clock = fetch!(2, open: false);
                let base = Self::pointer(bus, byte);
                Self::index(base, self.y, clock + 2 * CYCLE, $usage)
            }};
        }
        // The zero page is always RAM.
        macro_rules! read {
            (zp, $place:expr) => { read!(@ram $place) };
            (zpx, $place:expr) => { read!(@ram $place) };
            (zpy, $place:expr) => { read!(@ram $place) };
            (@ram $place:expr) => {{
                let (address, clock): Place = $place;
                (bus.read_ram(address), clock + CYCLE)
            }};
            ($mode:ident, $place:expr) => {{
                let (address, clock): Place = $place;
                bus.read(address, clock)
            }};
        }
        macro_rules! write {
            (zp, $place:expr, $value:expr) => { write!(@ram $place, $value) };
            (zpx, $place:expr, $value:expr) => { write!(@ram $place, $value) };
            (zpy, $place:expr, $value:expr) => { write!(@ram $place, $value) };
            (@ram $place:expr, $value:expr) => {{
                let (address, clock): Place = $place;
                bus.write_ram(address, $value);
                clock + CYCLE
            }};
            ($mode:ident, $place:expr, $value:expr) => {{
                let (address, clock): Place = $place;
                bus.write(address, $value, clock)
            }};
        }
        macro_rules! load {
            (imm) => {
                (byte, fetch!(2, open: true))
            };
            ($mode:ident) => {{
                let place = place!($mode, Use::Load);
                read!($mode, place)
            }};
        }
        // An instruction that takes a value: `op!(adc, abx)`, `op!(cmp a, zp)`.
        macro_rules! op {
            (cmp $register:ident, $mode:ident) => {{
                let (value, clock) = load!($mode);
                self.compare(self.$register, value);
                clock
            }};
            // Decimal mode takes a cycle to correct the result.
            (adjusted $apply:ident, $mode:ident) => {{
                let (value, clock) = load!($mode);
                self.$apply(value);
                clock + i64::from(self.decimal) * CYCLE
            }};
            ($apply:ident, $mode:ident) => {{
                let (value, clock) = load!($mode);
                self.$apply(value);
                clock
            }};
        }
        macro_rules! store {
            ($value:expr, $mode:ident) => {{
                let place = place!($mode, Use::Other);
                write!($mode, place, $value)
            }};
        }
        // Read, change, write back.
        macro_rules! modify {
            ($change:ident, $mode:ident) => {
                modify!($change, $mode, Use::Other)
            };
            ($change:ident, $mode:ident, $usage:expr) => {{
                let place = place!($mode, $usage);
                let (value, clock) = read!($mode, place);
                let value = self.$change(value);
                write!($mode, (place.0, clock + CYCLE), value)
            }};
        }
        macro_rules! implied {
            ($body:expr) => {{
                let clock = fetch!(1, open: true);
                $body;
                clock + CYCLE
            }};
        }
        // One byte, then `$cycles` more, one of them on the stack.
        macro_rules! stack {
            ($cycles:literal, $body:expr) => {{
                let clock = fetch!(1, open: false);
                $body;
                clock + $cycles * CYCLE
            }};
        }
        macro_rules! push {
            ($register:ident) => {
                stack!(2, self.push(bus, self.$register))
            };
        }
        macro_rules! pull {
            ($set:ident) => {
                stack!(3, {
                    let value = self.pull(bus);
                    self.$set(value);
                })
            };
        }
        macro_rules! branch {
            ($taken:expr) => {{
                let taken = $taken;
                let clock = fetch!(2, open: true);
                self.branch(bus, byte, taken, clock)
            }};
        }

        match code as u8 {
            0x00 => self.aside(bus, clock, Self::brk),
            0x01 => op!(ora, izx),
            0x04 => modify!(tsb, zp),
            0x05 => op!(ora, zp),
            0x06 => modify!(asl, zp),
            0x08 => stack!(2, self.push(bus, self.status() | BREAK | UNUSED)),
            0x09 => op!(ora, imm),
            0x0A => implied!(self.a = self.asl(self.a)),
            0x0C => modify!(tsb, abs),
            0x0D => op!(ora, abs),
            0x0E => modify!(asl, abs),
            0x10 => branch!(self.negative & 0x80 == 0),
            0x11 => op!(ora, izy),
            0x12 => op!(ora, izp),
            0x14 => modify!(trb, zp),
            0x15 => op!(ora, zpx),
            0x16 => modify!(asl, zpx),
            0x18 => implied!(self.carry = 0),
            0x19 => op!(ora, aby),
            0x1A => implied!(self.a = self.inc(self.a)),
            0x1C => modify!(trb, abs),
            0x1D => op!(ora, abx),
            0x1E => modify!(asl, abx, Use::Load),
            0x20 => {
                let clock = fetch!(3, open: false);
                let back = self.pc.wrapping_sub(1);
                self.push(bus, (back >> 8) as u8);
                self.push(bus, back as u8);
                self.pc = word;
                clock + 3 * CYCLE
            }
            0x21 => op!(and, izx),
            0x24 => op!(bit, zp),
            0x25 => op!(and, zp),
            0x26 => modify!(rol, zp),
            0x28 => {
                let clock = fetch!(1, open: false) + 3 * CYCLE;
                self.aside(bus, clock, Self::plp)
            }
            0x29 => op!(and, imm),
            0x2A => implied!(self.a = self.rol(self.a)),
            0x2C => op!(bit, abs),
            0x2D => op!(and, abs),
            0x2E => modify!(rol, abs),
            0x30 => branch!(self.negative & 0x80 != 0),
            0x31 => op!(and, izy),
            0x32 => op!(and, izp),
            0x34 => op!(bit, zpx),
            0x35 => op!(and, zpx),
            0x36 => modify!(rol, zpx),
            0x38 => implied!(self.carry = 1),
            0x39 => op!(and, aby),
            0x3A => implied!(self.a = self.dec(self.a)),
            0x3C => op!(bit, abx),
            0x3D => op!(and, abx),
            0x3E => modify!(rol, abx, Use::Load),
            0x40 => {
                let clock = fetch!(1, open: false) + 5 * CYCLE;
                self.aside(bus, clock, Self::rti)
            }
            0x41 => op!(eor, izx),
            0x45 => op!(eor, zp),
            0x46 => modify!(lsr, zp),
            0x48 => push!(a),
            0x49 => op!(eor, imm),
            0x4A => implied!(self.a = self.lsr(self.a)),
            0x4C => {
                let clock = fetch!(3, open: true);
                self.jump(bus, word, clock)
            }
            0x4D => op!(eor, abs),
            0x4E => modify!(lsr, abs),
            0x50 => branch!(!self.overflow),
            0x51 => op!(eor, izy),
            0x52 => op!(eor, izp),
            0x55 => op!(eor, zpx),
            0x56 => modify!(lsr, zpx),
            0x58 => {
                let clock = fetch!(1, open: true) + CYCLE;
                if std::mem::take(&mut self.irq_off) {
                    bus.irq_allowed(clock, true);
                }
                clock
            }
            0x59 => op!(eor, aby),
            0x5A => push!(y),
            0x5D => op!(eor, abx),
            0x5E => modify!(lsr, abx, Use::Load),
            0x60 => {
                let clock = fetch!(1, open: false);
                self.pc = self.pull_word(bus).wrapping_add(1);
                clock + 5 * CYCLE
            }
            0x61 => op!(adjusted adc, izx),
            0x64 => store!(0, zp),
            0x65 => op!(adjusted adc, zp),
            0x66 => modify!(ror, zp),
            0x68 => pull!(lda),
            0x69 => op!(adjusted adc, imm),
            0x6A => implied!(self.a = self.ror(self.a)),
            0x6C | 0x7C => {
                let at = word.wrapping_add(if code as u8 == 0x7C { self.x.into() } else { 0 });
                let clock = fetch!(3, open: false) + CYCLE;
                let (low, clock) = bus.read(at, clock);
                let (high, clock) = bus.read(at.wrapping_add(1), clock);
                self.jump(bus, u16::from_le_bytes([low, high]), clock)
            }
            0x6D => op!(adjusted adc, abs),
            0x6E => modify!(ror, abs),
            0x70 => branch!(self.overflow),
            0x71 => op!(adjusted adc, izy),
            0x72 => op!(adjusted adc, izp),
            0x74 => store!(0, zpx),
            0x75 => op!(adjusted adc, zpx),
            0x76 => modify!(ror, zpx),
            0x78 => {
                let clock = fetch!(1, open: true) + CYCLE;
                if !std::mem::replace(&mut self.irq_off, true) {
                    bus.irq_forbidden(clock);
                }
                clock
            }
            0x79 => op!(adjusted adc, aby),
            0x7A => pull!(ldy),
            0x7D => op!(adjusted adc, abx),
            0x7E => modify!(ror, abx, Use::Load),
            0x80 => branch!(true),
            0x81 => store!(self.a, izx),
            0x84 => store!(self.y, zp),
            0x85 => store!(self.a, zp),
            0x86 => store!(self.x, zp),
            0x88 => implied!(self.y = self.dec(self.y)),
            0x89 => {
                // Unlike the other BITs this one leaves N and V alone.
                self.zero = self.a & byte;
                fetch!(2, open: true)
            }
            0x8A => implied!(self.lda(self.x)),
            0x8C => store!(self.y, abs),
            0x8D => store!(self.a, abs),
            0x8E => store!(self.x, abs),
            0x90 => branch!(self.carry == 0),
            0x91 => store!(self.a, izy),
            0x92 => store!(self.a, izp),
            0x94 => store!(self.y, zpx),
            0x95 => store!(self.a, zpx),
            0x96 => store!(self.x, zpy),
            0x98 => implied!(self.lda(self.y)),
            0x99 => store!(self.a, aby),
            0x9A => implied!(self.s = self.x),
            0x9C => store!(0, abs),
            0x9D => store!(self.a, abx),
            0x9E => store!(0, abx),
            0xA0 => op!(ldy, imm),
            0xA1 => op!(lda, izx),
            0xA2 => op!(ldx, imm),
            0xA4 => op!(ldy, zp),
            0xA5 => op!(lda, zp),
            0xA6 => op!(ldx, zp),
            0xA8 => implied!(self.ldy(self.a)),
            0xA9 => op!(lda, imm),
            0xAA => implied!(self.ldx(self.a)),
            0xAC => op!(ldy, abs),
            0xAD => op!(lda, abs),
            0xAE => op!(ldx, abs),
            0xB0 => branch!(self.carry != 0),
            0xB1 => op!(lda, izy),
            0xB2 => op!(lda, izp),
            0xB4 => op!(ldy, zpx),
            0xB5 => op!(lda, zpx),
            0xB6 => op!(ldx, zpy),
            0xB8 => implied!(self.overflow = false),
            0xB9 => op!(lda, aby),
            0xBA => implied!(self.ldx(self.s)),
            0xBC => op!(ldy, abx),
            0xBD => op!(lda, abx),
            0xBE => op!(ldx, aby),
            0xC0 => op!(cmp y, imm),
            0xC1 => op!(cmp a, izx),
            0xC4 => op!(cmp y, zp),
            0xC5 => op!(cmp a, zp),
            0xC6 => modify!(dec, zp),
            0xC8 => implied!(self.y = self.inc(self.y)),
            0xC9 => op!(cmp a, imm),
            0xCA => implied!(self.x = self.dec(self.x)),
            0xCC => op!(cmp y, abs),
            0xCD => op!(cmp a, abs),
            0xCE => modify!(dec, abs),
            0xD0 => branch!(self.zero != 0),
            0xD1 => op!(cmp a, izy),
            0xD2 => op!(cmp a, izp),
            0xD5 => op!(cmp a, zpx),
            0xD6 => modify!(dec, zpx),
            0xD8 => implied!(self.decimal = false),
            0xD9 => op!(cmp a, aby),
            0xDA => push!(x),
            0xDD => op!(cmp a, abx),
            0xDE => modify!(dec, abx),
            0xE0 => op!(cmp x, imm),
            0xE1 => op!(adjusted sbc, izx),
            0xE4 => op!(cmp x, zp),
            0xE5 => op!(adjusted sbc, zp),
            0xE6 => modify!(inc, zp),
            0xE8 => implied!(self.x = self.inc(self.x)),
            0xE9 => op!(adjusted sbc, imm),
            0xEA => fetch!(1, open: true) + CYCLE,
            0xEC => op!(cmp x, abs),
            0xED => op!(adjusted sbc, abs),
            0xEE => modify!(inc, abs),
            0xF0 => branch!(self.zero == 0),
            0xF1 => op!(adjusted sbc, izy),
            0xF2 => op!(adjusted sbc, izp),
            0xF5 => op!(adjusted sbc, zpx),
            0xF6 => modify!(inc, zpx),
            0xF8 => implied!(self.decimal = true),
            0xF9 => op!(adjusted sbc, aby),
            0xFA => pull!(ldx),
            0xFD => op!(adjusted sbc, abx),
            0xFE => modify!(inc, abx),
            // All that is left is named, so that there is no need to check for more.
            0x07 | 0x17 | 0x27 | 0x37 | 0x47 | 0x57 | 0x67 | 0x77 | 0x87 | 0x97 | 0xA7 | 0xB7
            | 0xC7 | 0xD7 | 0xE7 | 0xF7 => self.aside(bus, clock, |cpu, bus, clock| {
                cpu.change_bit(bus, code, clock)
            }),
            0x0F | 0x1F | 0x2F | 0x3F | 0x4F | 0x5F | 0x6F | 0x7F | 0x8F | 0x9F | 0xAF | 0xBF
            | 0xCF | 0xDF | 0xEF | 0xFF => self.aside(bus, clock, |cpu, bus, clock| {
                cpu.branch_on_bit(bus, code, clock)
            }),
            0x03 | 0x13 | 0x23 | 0x33 | 0x43 | 0x53 | 0x63 | 0x73 | 0x83 | 0x93 | 0xA3 | 0xB3
            | 0xC3 | 0xD3 | 0xE3 | 0xF3 | 0x0B | 0x1B | 0x2B | 0x3B | 0x4B | 0x5B | 0x6B | 0x7B
            | 0x8B | 0x9B | 0xAB | 0xBB | 0xCB | 0xDB | 0xEB | 0xFB => {
                // No interrupt can come right after one of these.
                let clock = fetch!(1, open: true);
                bus.uninterruptible_at = clock;
                clock
            }
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xC2 | 0xE2 | 0x44 | 0x54 | 0xD4 | 0xF4 | 0x5C
            | 0xDC | 0xFC => self.aside(bus, clock, |cpu, bus, clock| {
                cpu.do_nothing(bus, code, clock)
            }),
        }
    }

    /// RMB, SMB: bit instructions of the Lynx II, like the next.
    fn change_bit(&mut self, bus: &mut Bus, code: u32, clock: i64) -> i64 {
        let (opcode, address) = (code as u8, u16::from((code >> 8) as u8));
        let clock = clock + self.fetch::<2>(bus.paged);
        self.pc = self.pc.wrapping_add(2);
        self.open = false;
        let bit = 1 << (opcode >> 4 & 7);
        let value = bus.read_ram(address);
        let value = if opcode & 0x80 == 0 {
            value & !bit
        } else {
            value | bit
        };
        bus.write_ram(address, value);
        clock + 3 * CYCLE
    }

    /// BBR, BBS: the look at the zero page comes before the distance is read.
    fn branch_on_bit(&mut self, bus: &mut Bus, code: u32, clock: i64) -> i64 {
        let opcode = code as u8;
        let clock = clock + self.fetch::<2>(bus.paged) + 2 * CYCLE;
        self.pc = self.pc.wrapping_add(3);
        let value = bus.read_ram(u16::from((code >> 8) as u8));
        let set = value >> (opcode >> 4 & 7) & 1 != 0;
        let taken = set == (opcode & 0x80 != 0);
        self.branch(bus, (code >> 16) as u8, taken, clock)
    }

    /// Opcodes without a function, except that one stands for the boot ROM's in its area.
    fn do_nothing(&mut self, bus: &mut Bus, code: u32, clock: i64) -> i64 {
        let (bytes, cycles) = match code as u8 {
            0x02 => {
                if let Some(clock) = bus.boot_rom_call(self, clock) {
                    return clock;
                }
                (2, 2)
            }
            0x44 => (2, 3),
            0x54 | 0xD4 | 0xF4 => (2, 4),
            0x5C => (3, 8),
            0xDC | 0xFC => (3, 4),
            _ => (2, 2),
        };
        let clock = clock
            + if bytes == 3 {
                self.fetch::<3>(bus.paged)
            } else {
                self.fetch::<2>(bus.paged)
            };
        self.pc = self.pc.wrapping_add(bytes);
        self.open = cycles == 2;
        clock + CYCLE * i64::from(cycles - bytes)
    }
}
