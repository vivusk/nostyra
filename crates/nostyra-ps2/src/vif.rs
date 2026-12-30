//! The units that unpack data for the vector units.

use crate::console::Console;
use crate::float::four::each;
use crate::hardware::{irq, FIRST_VIF, SECOND_VIF};
use crate::vu::Vu;

/// Registers and state of one of the two units.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Vif {
    pub stat: u32,
    pub err: u32,
    pub mark: u32,
    pub cycle: u32,
    pub mode: u32,
    pub mask: u32,
    pub code: u32,
    pub itops: u32,
    pub base: u32,
    pub offset: u32,
    pub tops: u32,
    pub itop: u32,
    pub top: u32,
    pub row: [u32; 4],
    pub column: [u32; 4],
    /// Data that waits; `at` is where it goes on.
    pub waiting: Vec<u8>,
    at: usize,
    /// Stopped by a code with an interrupt, until the program lets it go on.
    pub stopped: bool,
    /// What the code before still wants.
    wanted: Wanted,
    /// The second path to the graphics chip.
    pub path: crate::gif::Path,
}

kept!(Vif {
    stat,
    err,
    mark,
    cycle,
    mode,
    mask,
    code,
    itops,
    base,
    offset,
    tops,
    itop,
    top,
    row,
    column,
    waiting,
    at,
    stopped,
    wanted,
    path
});

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Wanted {
    #[default]
    Code,
    Mask,
    Row(u32),
    Column(u32),
    /// Place in bytes, bytes to come.
    Program(u32, u32),
    /// Bytes to come.
    Direct(u32),
    Unpack(Unpack),
}

kept_choice!(Wanted {
    0 Code,
    1 Mask,
    2 Row(from),
    3 Column(from),
    4 Program(place, left),
    5 Direct(left),
    6 Unpack(unpack),
});

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Unpack {
    kind: u32,
    masked: bool,
    signed: bool,
    /// Vectors still to write.
    left: u32,
    address: u32,
    /// Where in the cycle the next one is.
    step: u32,
}

kept!(Unpack {
    kind,
    masked,
    signed,
    left,
    address,
    step
});

const STAT_DOUBLE: u32 = 1 << 7;
const STAT_INTERRUPT: u32 = 1 << 11;
const STAT_STOPPED: u32 = 1 << 10;

impl Vif {
    pub fn data(&self) -> usize {
        self.waiting.len() - self.at
    }

    pub fn is_possible(&self) -> bool {
        self.at <= self.waiting.len()
    }

    /// Throws everything away, as FBRST does.
    pub fn reset(&mut self) {
        let path = self.path;
        *self = Self {
            path,
            ..Self::default()
        };
    }

    pub fn go_on(&mut self) {
        self.stopped = false;
        self.stat &= !(STAT_INTERRUPT | STAT_STOPPED | 1 << 8 | 1 << 9 | 1 << 12 | 1 << 13);
    }

    fn word(&self, at: usize) -> u32 {
        let b = &self.waiting[at..at + 4];
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    fn swap_buffers(&mut self) {
        self.top = self.tops;
        if self.stat & STAT_DOUBLE != 0 {
            self.tops = self.base;
        } else {
            self.tops = self.base + self.offset;
        }
        self.stat ^= STAT_DOUBLE;
    }

    /// What `mix` does with a mask and without a mode.
    fn masks(&self) -> Masks {
        each(|line| {
            let choice = each(|i| self.mask >> (line * 8 + i * 2) & 3);
            let all_if = |is: bool| if is { u32::MAX } else { 0 };
            [
                each(|i| all_if(choice[i] == 0)),
                each(|i| match choice[i] {
                    1 => self.row[i],
                    2 => self.column[line],
                    _ => 0,
                }),
                each(|i| all_if(choice[i] == 3)),
            ]
        })
    }

    /// The words of a vector: those that a mask replaces come from the registers.
    fn mix(&mut self, unpack: &Unpack, from: [u32; 4], old: [u32; 4]) -> [u32; 4] {
        let mut out = from;
        let line = unpack.step.min(3);
        for (i, word) in out.iter_mut().enumerate() {
            let choice = if unpack.masked {
                self.mask >> (line * 8 + i as u32 * 2) & 3
            } else {
                0
            };
            match choice {
                0 => match self.mode & 3 {
                    1 => *word = word.wrapping_add(self.row[i]),
                    2 => {
                        *word = word.wrapping_add(self.row[i]);
                        self.row[i] = *word;
                    }
                    _ => {}
                },
                1 => *word = self.row[i],
                2 => *word = self.column[line as usize],
                _ => *word = old[i],
            }
        }
        out
    }
}

/// Bytes of a packed vector of each kind.
const fn packed_bytes(kind: u32) -> u32 {
    if kind == 15 {
        2
    } else {
        ((kind >> 2) + 1) * (4 >> (kind & 3))
    }
}

/// One word of a packed vector.
#[inline(always)]
fn part(kind: u32, signed: bool, bytes: &[u8], i: usize) -> u32 {
    match kind & 3 {
        0 => {
            let b = &bytes[i * 4..];
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        }
        1 => {
            let half = u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]);
            if signed {
                half as i16 as u32
            } else {
                half.into()
            }
        }
        _ if signed => bytes[i] as i8 as u32,
        _ => bytes[i].into(),
    }
}

#[inline(always)]
fn unpacked(kind: u32, signed: bool, bytes: &[u8]) -> [u32; 4] {
    if kind == 15 {
        let all = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        return [
            (all & 31) << 3,
            (all >> 5 & 31) << 3,
            (all >> 10 & 31) << 3,
            (all >> 15) << 7,
        ];
    }
    // Not a closure: that would not be copied into the loops for each kind.
    macro_rules! part {
        ($i:literal) => {
            part(kind, signed, bytes, $i)
        };
    }
    match kind >> 2 {
        0 => [part!(0); 4],
        // The words that are not there are what the unit has at hand.
        1 => {
            let (x, y) = (part!(0), part!(1));
            [x, y, x, y]
        }
        2 => [part!(0), part!(1), part!(2), 0],
        _ => [part!(0), part!(1), part!(2), part!(3)],
    }
}

/// For each line of a cycle: the bits to take from the data, the bits that a register
/// gives, and those that stay.
type Masks = [[[u32; 4]; 3]; 4];

impl Unpack {
    /// Most data goes to its place as it is, or with fields that a mask replaces. Gives the
    /// bytes it took of `data`: all that is there, or what was wanted. `cl` and `wl`: the
    /// cycle, without filling.
    fn plain(
        &mut self,
        vu: &mut Vu,
        data: &[u8],
        masks: Option<&Masks>,
        cl: u32,
        wl: u32,
    ) -> usize {
        macro_rules! each_kind {
            ($($kind:literal)*) => {
                match (self.kind, self.signed) {
                    $(($kind, true) => self.plain_of::<$kind, true>(vu, data, masks, cl, wl),
                    ($kind, _) => self.plain_of::<$kind, false>(vu, data, masks, cl, wl),)*
                    _ => 0,
                }
            };
        }
        each_kind!(0 1 2 4 5 6 8 9 10 12 13 14 15)
    }

    fn plain_of<const KIND: u32, const SIGNED: bool>(
        &mut self,
        vu: &mut Vu,
        data: &[u8],
        masks: Option<&Masks>,
        cl: u32,
        wl: u32,
    ) -> usize {
        let bytes = packed_bytes(KIND) as usize;
        let vectors = (data.len() / bytes).min(self.left as usize);
        for data in data[..vectors * bytes].chunks_exact(bytes) {
            let mut value = unpacked(KIND, SIGNED, data);
            if let Some(masks) = masks {
                let [taken, set, kept] = &masks[self.step.min(3) as usize];
                let old = vu.load(self.address);
                value = each(|i| value[i] & taken[i] | set[i] | old[i] & kept[i]);
            }
            vu.store(self.address, 15, value);
            self.address += 1;
            self.step += 1;
            if self.step >= wl {
                self.step = 0;
                self.address += cl - wl;
            }
        }
        self.left -= vectors as u32;
        vectors * bytes
    }
}

impl Console {
    fn vif(&mut self, unit: usize) -> &mut Vif {
        &mut self.vifs[unit]
    }

    /// Data for one of the units. It goes as far as it can.
    pub fn feed_vif(&mut self, unit: usize, data: &[u8]) {
        let vif = self.vif(unit);
        if vif.at > 0 {
            vif.waiting.drain(..vif.at);
            vif.at = 0;
        }
        vif.waiting.extend_from_slice(data);
        self.run_vif(unit);
    }

    pub fn run_vif(&mut self, unit: usize) {
        while !self.vif(unit).stopped {
            let vif = self.vif(unit);
            let here = vif.data() as u32;
            let at = vif.at;
            match vif.wanted {
                Wanted::Code => {
                    if here < 4 {
                        break;
                    }
                    let code = vif.word(at);
                    vif.at += 4;
                    self.vif_code(unit, code);
                }
                Wanted::Mask => {
                    if here < 4 {
                        break;
                    }
                    vif.mask = vif.word(at);
                    vif.at += 4;
                    vif.wanted = Wanted::Code;
                }
                Wanted::Row(i) | Wanted::Column(i) => {
                    if here < 4 {
                        break;
                    }
                    let word = vif.word(at);
                    vif.at += 4;
                    let rows = matches!(vif.wanted, Wanted::Row(_));
                    let to = if rows { &mut vif.row } else { &mut vif.column };
                    to[i as usize] = word;
                    vif.wanted = match (i, rows) {
                        (3, _) => Wanted::Code,
                        (_, true) => Wanted::Row(i + 1),
                        _ => Wanted::Column(i + 1),
                    };
                }
                Wanted::Program(to, bytes) => {
                    let count = here.min(bytes) & !7;
                    if count == 0 {
                        break;
                    }
                    let data = std::mem::take(&mut vif.waiting);
                    vif.at += count as usize;
                    vif.wanted = if count == bytes {
                        Wanted::Code
                    } else {
                        Wanted::Program(to + count, bytes - count)
                    };
                    self.load_program(unit, to as usize, &data[at..at + count as usize]);
                    self.vif(unit).waiting = data;
                }
                Wanted::Direct(bytes) => {
                    let count = here.min(bytes) & !15;
                    if count == 0 {
                        break;
                    }
                    let data = std::mem::take(&mut vif.waiting);
                    vif.at += count as usize;
                    vif.wanted = if count == bytes {
                        Wanted::Code
                    } else {
                        Wanted::Direct(bytes - count)
                    };
                    let mut path = vif.path;
                    path.take(&mut self.gs, &data[at..at + count as usize], false);
                    let vif = self.vif(unit);
                    vif.path = path;
                    vif.waiting = data;
                }
                Wanted::Unpack(unpack) => {
                    if !self.unpack(unit, unpack) {
                        break;
                    }
                }
            }
        }
        if unit == 1 {
            self.run_third_path();
        }
    }

    fn vif_code(&mut self, unit: usize, code: u32) {
        let (number, count, value) = (code >> 24 & 0x7F, code >> 16 & 0xFF, code & 0xFFFF);
        if unit == 1 && number != 6 {
            self.run_third_path();
        }
        let vif = self.vif(unit);
        vif.code = code;
        match number {
            0x01 => vif.cycle = value,
            0x02 => {
                vif.offset = value & 0x3FF;
                vif.stat &= !STAT_DOUBLE;
                vif.tops = vif.base;
            }
            0x03 => vif.base = value & 0x3FF,
            0x04 => vif.itops = value & 0x3FF,
            0x05 => vif.mode = value & 3,
            0x06 => self.mask_third_path(value >> 15 & 1 != 0),
            0x07 => {
                vif.mark = value;
                vif.stat |= 1 << 6;
            }
            0x14 | 0x15 => self.start_unit(unit, Some(value)),
            0x17 => self.start_unit(unit, None),
            0x20 => vif.wanted = Wanted::Mask,
            0x30 => vif.wanted = Wanted::Row(0),
            0x31 => vif.wanted = Wanted::Column(0),
            0x4A => {
                let pairs = if count == 0 { 256 } else { count };
                vif.wanted = Wanted::Program(value * 8, pairs * 8);
            }
            0x50 | 0x51 => {
                let quads = if value == 0 { 0x1_0000 } else { value };
                vif.wanted = Wanted::Direct(quads * 16);
            }
            0x60..=0x7F => {
                let kind = number & 15;
                let left = if count == 0 { 256 } else { count };
                let mut address = value & 0x3FF;
                if unit == 1 && value >> 15 & 1 != 0 {
                    address += vif.tops;
                }
                vif.wanted = Wanted::Unpack(Unpack {
                    kind,
                    masked: number & 16 != 0,
                    signed: value >> 14 & 1 == 0,
                    left,
                    address,
                    step: 0,
                });
            }
            // nop, and those that wait for what is always over here.
            _ => {}
        }
        if code >> 31 != 0 {
            let vif = self.vif(unit);
            vif.stat |= STAT_INTERRUPT | STAT_STOPPED;
            vif.stopped = true;
            self.interrupt(if unit == 0 { irq::VIF0 } else { irq::VIF1 });
        }
    }

    fn unpack(&mut self, unit: usize, mut unpack: Unpack) -> bool {
        let bytes = packed_bytes(unpack.kind) as usize;
        let mut vif = std::mem::take(&mut self.vifs[unit]);
        let vu = if unit == 0 {
            &mut self.vu0
        } else {
            &mut self.vu1
        };
        let (cl, wl) = match (vif.cycle & 0xFF, vif.cycle >> 8 & 0xFF) {
            (cl, 0) => (cl.max(1), cl.max(1)),
            cycle => cycle,
        };
        let mut used = 0;
        if matches!(vif.mode & 3, 0 | 3) && wl <= cl {
            let masks = unpack.masked.then(|| vif.masks());
            used = unpack.plain(vu, &vif.waiting[vif.at..], masks.as_ref(), cl, wl);
        }
        while unpack.left > 0 {
            let filling = wl > cl && unpack.step >= cl;
            let from = if filling {
                [0; 4]
            } else {
                let Some(data) = vif.waiting.get(vif.at + used..vif.at + used + bytes) else {
                    break;
                };
                used += bytes;
                unpacked(unpack.kind, unpack.signed, data)
            };
            let old = vu.load(unpack.address);
            let value = vif.mix(&unpack, from, old);
            vu.store(unpack.address, 15, value);
            unpack.address += 1;
            unpack.step += 1;
            unpack.left -= 1;
            if unpack.step >= wl {
                unpack.step = 0;
                if cl > wl {
                    unpack.address += cl - wl;
                }
            }
        }
        let over = unpack.left == 0;
        vif.at += used;
        if over {
            // The last word may have bytes to spare. Data comes in whole words.
            vif.at += vif.data() % 4;
            vif.wanted = Wanted::Code;
        } else {
            vif.wanted = Wanted::Unpack(unpack);
        }
        self.vifs[unit] = vif;
        over
    }

    fn load_program(&mut self, unit: usize, to: usize, data: &[u8]) {
        let vu = if unit == 0 {
            &mut self.vu0
        } else {
            &mut self.vu1
        };
        let changed = vu.write_code(to, data);
        if changed {
            self.programs_changed(unit);
        }
    }

    fn start_unit(&mut self, unit: usize, pc: Option<u32>) {
        let vif = self.vif(unit);
        vif.itop = vif.itops;
        if unit == 1 {
            vif.swap_buffers();
        }
        let (top, itop) = (vif.top, vif.itop);
        if unit == 0 {
            self.vu0.itop = itop;
            let pc = pc.unwrap_or(self.vu0.pc);
            self.run_vu0(pc);
        } else {
            self.vu1.top = top;
            self.vu1.itop = itop;
            let pc = pc.unwrap_or(self.vu1.pc);
            self.start_vu1(pc);
        }
    }

    pub fn read_vif(&mut self, unit: usize, register: u32) -> u32 {
        let vif = self.vif(unit);
        match register {
            0x00 => {
                let quads = (vif.data() as u32 / 16).min(if unit == 0 { 8 } else { 16 });
                vif.stat | quads << 24
            }
            0x20 => vif.err,
            0x30 => vif.mark,
            0x40 => vif.cycle,
            0x50 => vif.mode,
            0x70 => vif.mask,
            0x80 => vif.code,
            0x90 => vif.itops,
            0xA0 if unit == 1 => vif.base,
            0xB0 if unit == 1 => vif.offset,
            0xC0 if unit == 1 => vif.tops,
            0xD0 => vif.itop,
            0xE0 if unit == 1 => vif.top,
            0x100..=0x130 => vif.row[register as usize >> 4 & 3],
            0x140..=0x170 => vif.column[register as usize >> 4 & 3],
            _ => 0,
        }
    }

    pub fn write_vif(&mut self, unit: usize, register: u32, value: u32) {
        let vif = self.vif(unit);
        match register {
            // The direction of the queue; the graphics chip may send back.
            0x00 if unit == 1 => {
                vif.stat = vif.stat & !(1 << 23) | value & 1 << 23;
            }
            0x10 => {
                if value & 1 != 0 {
                    vif.reset();
                }
                if value & 8 != 0 {
                    vif.go_on();
                    self.run_vif(unit);
                    self.vif_went_on(unit);
                }
            }
            0x20 => vif.err = value & 7,
            0x30 => {
                vif.mark = value & 0xFFFF;
                vif.stat &= !(1 << 6);
            }
            _ => {}
        }
    }

    /// The address of a unit's registers, or nothing.
    pub fn vif_register(at: u32) -> Option<(usize, u32)> {
        match at & !0x3FF {
            FIRST_VIF => Some((0, at & 0x3F0)),
            SECOND_VIF => Some((1, at & 0x3F0)),
            _ => None,
        }
    }
}
