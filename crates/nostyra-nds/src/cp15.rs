//! The ARM9's system control coprocessor: caches, tightly coupled memory, protection.
//!
//! The caches' contents are not emulated: every write is seen by everybody at once. What
//! the protection unit forbids is allowed. Only what is cached counts, for the timing.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM9};

const PROTECTION: u32 = 1;
const DATA_CACHE: u32 = 1 << 2;
const DTCM_ON: u32 = 1 << 16;
const DTCM_WRITE_ONLY: u32 = 1 << 17;
const ITCM_ON: u32 = 1 << 18;
const ITCM_WRITE_ONLY: u32 = 1 << 19;

#[derive(Clone, PartialEq, Debug)]
pub struct System {
    pub control: u32,
    /// Cachable data, cachable code, write buffer.
    regions_kept: [u32; 3],
    access: [u32; 2],
    regions: [u32; 8],
    pub dtcm: u32,
    pub itcm: u32,
}

state_fields!(System: control, regions_kept, access, regions, dtcm, itcm);

impl Default for System {
    fn default() -> Self {
        Self {
            control: 0x78,
            regions_kept: [0; 3],
            access: [0; 2],
            regions: [0; 8],
            dtcm: 0,
            itcm: 0,
        }
    }
}

impl System {
    /// Whether the data cache keeps the 4 KiB at an address.
    fn is_cached(&self, address: u32) -> bool {
        if self.control & (PROTECTION | DATA_CACHE) != PROTECTION | DATA_CACHE {
            return false;
        }
        // The region with the highest number counts.
        (0..8).rev().find_map(|i| {
            let region = self.regions[i];
            let size = region >> 1 & 31;
            let mask = if size >= 31 {
                0
            } else {
                u32::MAX << (size + 1)
            };
            (region & 1 != 0 && (address ^ region) & mask & !0xFFF == 0)
                .then_some(self.regions_kept[0] >> i & 1 != 0)
        }) == Some(true)
    }
}

impl Console {
    /// MCR and MRC. True if the processor goes to sleep or finds its memory elsewhere.
    pub(crate) fn coprocessor(&mut self, opcode: u32) -> bool {
        let register = (opcode >> 12 & 15) as u8;
        let field = |at: u32| opcode >> at & 15;
        let which = field(16) << 8 | field(0) << 4 | opcode >> 5 & 7;
        if opcode >> 20 & 1 != 0 {
            let value = self.read_system(which);
            if register != 15 {
                self.cores[ARM9].cpu.set_reg(register, value);
            }
            return false;
        }
        let value = self.cores[ARM9].cpu.reg(register);
        if matches!(which, 0x704 | 0x782) {
            self.halt(ARM9);
            return self.cores[ARM9].waits;
        }
        self.write_system(which, value)
    }

    fn read_system(&self, which: u32) -> u32 {
        let system = &self.system;
        match which {
            0x000 | 0x003..=0x007 => 0x4105_9461,
            0x001 => 0x0F0D_2112,
            0x002 => 0x0014_0180,
            0x100 => system.control,
            0x200 => system.regions_kept[0],
            0x201 => system.regions_kept[1],
            0x300 => system.regions_kept[2],
            0x502 => system.access[0],
            0x503 => system.access[1],
            0x600..=0x67F if which & 15 < 2 => system.regions[(which >> 4 & 7) as usize],
            0x910 => system.dtcm,
            0x911 => system.itcm,
            _ => 0,
        }
    }

    fn write_system(&mut self, which: u32, value: u32) -> bool {
        let system = &mut self.system;
        let target = match which {
            0x100 => {
                system.control = system.control & !0xF_F085 | value & 0xF_F085;
                return self.map_system(true);
            }
            0x200 => &mut system.regions_kept[0],
            0x201 => &mut system.regions_kept[1],
            0x300 => &mut system.regions_kept[2],
            0x502 => &mut system.access[0],
            0x503 => &mut system.access[1],
            0x600..=0x67F if which & 15 < 2 => &mut system.regions[(which >> 4 & 7) as usize],
            0x910 => &mut system.dtcm,
            0x911 => &mut system.itcm,
            _ => return false,
        };
        *target = value;
        // Not for the registers of the tightly coupled memory.
        self.map_system(which >> 8 != 9)
    }

    /// Tells the memory where everything lies now. True if something changed.
    pub(crate) fn map_system(&mut self, caches_change: bool) -> bool {
        let system = &self.system;
        let mut map = self.memory.map.clone();
        let size = |register: u32| 512u32.checked_shl(register >> 1 & 31).unwrap_or(0);
        let on = |enable, write_only| system.control & (enable | write_only) == enable;
        map.itcm = if on(ITCM_ON, ITCM_WRITE_ONLY) {
            size(system.itcm).clamp(0x1000, 0x0200_0000)
        } else {
            0
        };
        map.dtcm = if on(DTCM_ON, DTCM_WRITE_ONLY) {
            size(system.dtcm).clamp(0x1000, 0x0100_0000)
        } else {
            0
        };
        map.dtcm_base = system.dtcm & !0xFFF;
        if caches_change {
            for (i, pages) in map.cached.iter_mut().enumerate() {
                *pages = (0..64).fold(0, |pages, bit| {
                    let address = 0x0200_0000 + ((i as u32) << 18 | bit << 12);
                    pages | u64::from(system.is_cached(address)) << bit
                });
            }
        }
        if map == self.memory.map {
            return false;
        }
        // The time that fetching takes is part of the decoded code.
        if map.cached != self.memory.map.cached {
            self.cores[ARM9].code.clear();
        }
        let old = &self.memory.map;
        if map.cached == old.cached && map.itcm == old.itcm {
            self.memory.move_dtcm(map.dtcm_base, map.dtcm, &self.vram);
        } else {
            self.memory.map = map;
            self.memory.map_arm9(&self.vram);
        }
        self.cores[ARM9].code.leave_page();
        true
    }
}
