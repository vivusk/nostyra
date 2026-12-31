//! The registers of the VR4300, exceptions and address translation.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::Console;
use crate::fpu::Fpu;
use crate::memory::RAM;
use crate::save_state::fields;

pub mod status {
    pub const IE: u32 = 1;
    pub const EXL: u32 = 1 << 1;
    pub const ERL: u32 = 1 << 2;
    pub const BEV: u32 = 1 << 22;
    pub const FR: u32 = 1 << 26;
    pub const CU1: u32 = 1 << 29;
}

pub mod exception {
    pub const INTERRUPT: u32 = 0;
    pub const TLB_MODIFIED: u32 = 1;
    pub const TLB_LOAD: u32 = 2;
    pub const ADDRESS_LOAD: u32 = 4;
    pub const TRAP: u32 = 13;
    pub const COPROCESSOR: u32 = 11;
    pub const OVERFLOW: u32 = 12;
    pub const FPU: u32 = 15;
    /// Added to a code for a TLB miss, which has a handler of its own.
    pub const REFILL: u32 = 1 << 31;
}

/// COP0 registers by number.
pub mod cop0 {
    pub const INDEX: usize = 0;
    pub const RANDOM: usize = 1;
    pub const ENTRY_LO0: usize = 2;
    pub const ENTRY_LO1: usize = 3;
    pub const CONTEXT: usize = 4;
    pub const PAGE_MASK: usize = 5;
    pub const WIRED: usize = 6;
    pub const BAD_ADDRESS: usize = 8;
    pub const COUNT: usize = 9;
    pub const ENTRY_HI: usize = 10;
    pub const COMPARE: usize = 11;
    pub const STATUS: usize = 12;
    pub const CAUSE: usize = 13;
    pub const EPC: usize = 14;
    pub const PRID: usize = 15;
    pub const CONFIG: usize = 16;
    pub const LINKED_ADDRESS: usize = 17;
    pub const XCONTEXT: usize = 20;
    pub const ERROR_EPC: usize = 30;
}

/// The bits that this register has: the others stay 0, whoever writes it.
const ENTRY_HI: u64 = 0xC000_00FF_FFFF_E0FF;

#[derive(Clone, Copy, Default)]
pub struct TlbEntry {
    pub mask: u32,
    pub hi: u64,
    pub lo: [u32; 2],
}

nostyra_core_kit::state_fields!(TlbEntry: mask, hi, lo);

/// The last page of each kind that was looked up in the TLB.
#[derive(Clone, Copy)]
pub struct Page {
    pub virtual_page: u32,
    pub physical: u32,
}
/// So many are kept, each at the place that its lowest bits say.
const PAGES: usize = 32;
const NO_PAGE: Page = Page {
    virtual_page: u32::MAX,
    physical: 0,
};

pub struct Cpu {
    /// Register 32 swallows writes to register 0.
    pub r: [u64; 64],
    pub pc: u32,
    pub hi: u64,
    pub lo: u64,
    pub fpu: Fpu,
    pub cop0: [u64; 32],
    pub tlb: [TlbEntry; 32],
    pub linked: bool,
    /// The latch of COP2.
    pub cop2: u64,
    /// Results of the TLB that hold until it changes: loads, stores.
    pages: [[Page; PAGES]; 2],
}

impl StateItem for Cpu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        // The others are not real.
        if let Some(registers) = self.r.first_chunk_mut::<32>() {
            codec.field("registers", registers);
        }
        fields!(codec, self, pc, hi, lo, fpu, cop0, tlb, linked, cop2);
        if codec.is_loading() {
            self.r[0] = 0;
            for entry in &mut self.tlb {
                entry.mask &= 0x01FF_E000;
            }
        }
    }
}

/// Why an access did not work: code for Cause.
pub type Fault = u32;

impl Cpu {
    pub fn new() -> Self {
        let mut cop0 = [0; 32];
        cop0[cop0::RANDOM] = 31;
        cop0[cop0::STATUS] = 0x3400_0000;
        cop0[cop0::PRID] = 0xB22;
        cop0[cop0::CONFIG] = 0x7006_E463;
        cop0[cop0::EPC] = u64::MAX;
        cop0[cop0::ERROR_EPC] = u64::MAX;
        Self {
            r: [0; 64],
            pc: 0,
            hi: 0,
            lo: 0,
            fpu: Fpu::new(),
            cop0,
            tlb: [TlbEntry::default(); 32],
            linked: false,
            cop2: 0,
            pages: [[NO_PAGE; PAGES]; 2],
        }
    }

    #[inline(always)]
    pub fn status(&self) -> u32 {
        self.cop0[cop0::STATUS] as u32
    }

    pub fn forget_pages(&mut self) {
        self.pages = [[NO_PAGE; PAGES]; 2];
    }

    /// The entry of the TLB that covers an address, and which half of it.
    fn find(&self, address: u32) -> Option<(&TlbEntry, usize)> {
        let asid = self.cop0[cop0::ENTRY_HI] as u32 & 0xFF;
        self.tlb.iter().find_map(|entry| {
            let size = ((entry.mask | 0x1FFF) + 1) >> 1;
            let covered = !(entry.mask | 0x1FFF);
            let hi = entry.hi as u32;
            let global = entry.lo[0] & entry.lo[1] & 1 != 0;
            (address & covered == hi & covered && (global || hi & 0xFF == asid))
                .then_some((entry, usize::from(address & size != 0)))
        })
    }

    /// Where a mapped address is in physical memory.
    pub fn translate(&mut self, address: u32, write: bool) -> Result<u32, Fault> {
        match address >> 29 {
            4 | 5 => return Ok(address & 0x1FFF_FFFF),
            _ if self.status() & status::ERL != 0 && address >> 31 == 0 => return Ok(address),
            _ => {}
        }
        let place = address as usize >> 12 & (PAGES - 1);
        let page = self.pages[usize::from(write)][place];
        if page.virtual_page == address >> 12 {
            return Ok(page.physical | address & 0xFFF);
        }
        // Stores have the codes behind those of loads.
        let miss = exception::TLB_LOAD + u32::from(write);
        let Some((entry, half)) = self.find(address) else {
            return Err(miss | exception::REFILL);
        };
        let lo = entry.lo[half];
        if lo & 2 == 0 {
            return Err(miss);
        }
        if write && lo & 4 == 0 {
            return Err(exception::TLB_MODIFIED);
        }
        let inside = (entry.mask | 0x1FFF) >> 1;
        let physical = (lo >> 6 << 12) & !inside | address & inside;
        self.pages[usize::from(write)][place] = Page {
            virtual_page: address >> 12,
            physical: physical & !0xFFF,
        };
        Ok(physical)
    }

    fn write_entry(&mut self, index: usize) {
        let mask = self.cop0[cop0::PAGE_MASK] as u32 & 0x01FF_E000;
        // The upper bit of each pair counts for both.
        let upper = mask & 0x0155_4000;
        let mask = upper | upper >> 1;
        let global = self.cop0[cop0::ENTRY_LO0] & self.cop0[cop0::ENTRY_LO1] & 1;
        self.tlb[index & 31] = TlbEntry {
            mask,
            hi: self.cop0[cop0::ENTRY_HI] & !u64::from(mask),
            lo: [
                (self.cop0[cop0::ENTRY_LO0] & !1 | global) as u32,
                (self.cop0[cop0::ENTRY_LO1] & !1 | global) as u32,
            ],
        };
        self.forget_pages();
    }
}

impl Console {
    /// Goes to the handler of an exception that the instruction at `pc` raised.
    #[inline(never)]
    pub(crate) fn raise(&mut self, code: u32, pc: u32, in_slot: bool) {
        let number = code & 31;
        let old = self.cpu.status();
        let mut vector = 0x180;
        if old & status::EXL == 0 {
            let epc = if in_slot { pc.wrapping_sub(4) } else { pc };
            self.cpu.cop0[cop0::EPC] = epc as i32 as u64;
            if code & exception::REFILL != 0 {
                vector = 0;
            }
        }
        let cause = self.cpu.cop0[cop0::CAUSE] as u32 & 0xFF00;
        let unit = code >> 8 & 3;
        let delayed = if old & status::EXL == 0 {
            u32::from(in_slot) << 31
        } else {
            self.cpu.cop0[cop0::CAUSE] as u32 & 1 << 31
        };
        self.cpu.cop0[cop0::CAUSE] = (cause | number << 2 | unit << 28 | delayed).into();
        self.cpu.cop0[cop0::STATUS] = (old | status::EXL).into();
        let base = if old & status::BEV != 0 {
            0xBFC0_0200
        } else {
            0x8000_0000
        };
        self.cpu.pc = base + vector;
        self.next_event = 0;
    }

    /// Notes the address that an access failed at, for the handler.
    #[inline(never)]
    pub(crate) fn note_bad_address(&mut self, address: u32, code: Fault) {
        let long = address as i32 as u64;
        let c = &mut self.cpu.cop0;
        c[cop0::BAD_ADDRESS] = long;
        c[cop0::CONTEXT] =
            c[cop0::CONTEXT] & !0x7F_FFF0 | u64::from(address >> 13) << 4 & 0x7F_FFF0;
        c[cop0::XCONTEXT] = c[cop0::XCONTEXT] & !0x1_FFFF_FFFF
            | (long >> 13 & 0x7FF_FFFF) << 4
            | (long >> 62 & 3) << 31;
        if matches!(code & 31, 1..=3) {
            c[cop0::ENTRY_HI] = c[cop0::ENTRY_HI] & 0xFF | long & ENTRY_HI & !0x1FFF;
        }
    }

    pub(crate) fn read_cop0(&mut self, register: u8, now: u64) -> u64 {
        let register = usize::from(register & 31);
        match register {
            cop0::COUNT => (self.count_at(now) as u32).into(),
            cop0::RANDOM => {
                // Counts down with every instruction, from 31 to Wired.
                let wired = self.cpu.cop0[cop0::WIRED] & 31;
                31 - now % (32 - wired)
            }
            cop0::CAUSE => self.cpu.cop0[cop0::CAUSE] | u64::from(self.interrupt_lines()),
            _ => self.cpu.cop0[register],
        }
    }

    pub(crate) fn write_cop0(&mut self, register: u8, value: u64, now: u64) {
        let register = usize::from(register & 31);
        let old = self.cpu.cop0[register];
        let mask = |bits: u64| old & !bits | value & bits;
        self.cpu.cop0[register] = match register {
            cop0::INDEX => value & 0x8000_003F,
            cop0::ENTRY_LO0 | cop0::ENTRY_LO1 => value & 0x3FFF_FFFF,
            cop0::CONTEXT => mask(!0x7F_FFFF),
            cop0::XCONTEXT => mask(!0x1_FFFF_FFFF),
            cop0::PAGE_MASK => value & 0x01FF_E000,
            cop0::WIRED => value & 63,
            cop0::ENTRY_HI => {
                self.cpu.forget_pages();
                value & ENTRY_HI
            }
            cop0::COUNT => {
                self.set_count(value as u32, now);
                old
            }
            cop0::COMPARE => {
                self.cpu.cop0[cop0::CAUSE] &= !0x8000;
                self.set_compare(value as u32, now);
                value & 0xFFFF_FFFF
            }
            cop0::STATUS => {
                self.cpu.forget_pages();
                let full = value as u32 & status::FR != 0;
                self.code.set_full_fpu(full, &mut self.ram);
                value & 0xFF57_FFFF
            }
            cop0::CAUSE => mask(0x300),
            cop0::CONFIG => mask(0x0F00_800F),
            cop0::RANDOM | cop0::BAD_ADDRESS | cop0::PRID => old,
            _ => value,
        };
        self.next_event = 0;
    }

    /// TLB instructions and ERET. Returns where to go on, if it is not the next instruction.
    pub(crate) fn cop0_operation(&mut self, funct: u32, now: u64) -> Option<u32> {
        match funct {
            0x01 => {
                let entry = self.cpu.tlb[self.cpu.cop0[cop0::INDEX] as usize & 31];
                let c = &mut self.cpu.cop0;
                c[cop0::PAGE_MASK] = entry.mask.into();
                c[cop0::ENTRY_HI] = entry.hi;
                c[cop0::ENTRY_LO0] = entry.lo[0].into();
                c[cop0::ENTRY_LO1] = entry.lo[1].into();
                self.cpu.forget_pages();
            }
            0x02 => self.cpu.write_entry(self.cpu.cop0[cop0::INDEX] as usize),
            0x06 => {
                let index = self.read_cop0(cop0::RANDOM as u8, now) as usize;
                self.cpu.write_entry(index);
            }
            0x08 => {
                let hi = self.cpu.cop0[cop0::ENTRY_HI];
                let found = self.cpu.tlb.iter().position(|entry| {
                    let covered = !u64::from(entry.mask | 0x1FFF);
                    let global = entry.lo[0] & entry.lo[1] & 1 != 0;
                    (entry.hi ^ hi) & covered == 0 && (global || (entry.hi ^ hi) & 0xFF == 0)
                });
                self.cpu.cop0[cop0::INDEX] = found.map_or(0x8000_0000, |index| index as u64);
            }
            0x18 => {
                self.cpu.linked = false;
                self.next_event = 0;
                self.cpu.forget_pages();
                let old = self.cpu.status();
                let (bit, from) = if old & status::ERL != 0 {
                    (status::ERL, cop0::ERROR_EPC)
                } else {
                    (status::EXL, cop0::EPC)
                };
                self.cpu.cop0[cop0::STATUS] = (old & !bit).into();
                return Some(self.cpu.cop0[from] as u32);
            }
            _ => {}
        }
        None
    }

    /// Whether an interrupt is waiting that the program lets through.
    pub(crate) fn wants_interrupt(&self) -> bool {
        let state = self.cpu.status();
        state & (status::IE | status::EXL | status::ERL) == status::IE
            && state & 0xFF00 & (self.cpu.cop0[cop0::CAUSE] as u32 | self.interrupt_lines()) != 0
    }
}

/// Whether a physical address is in RAM.
pub fn is_ram(physical: u32) -> bool {
    (physical as usize) < RAM
}
