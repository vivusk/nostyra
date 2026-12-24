//! The processor's view of memory: where things lie and how long they take.
//!
//! RAM, video memory and the cartridge are one block, so that a normal access is one table
//! lookup and one bounds check. Everything else goes the slow way.

use crate::code::MARK_BITS;
use crate::console::Console;
use crate::cpu::Time;

/// Offsets in `Console::memory`. Work RAM comes first, in the order in which
/// RetroAchievements numbers it.
pub const IWRAM: usize = 0;
pub const EWRAM: usize = 0x8000;
pub const RAM_END: usize = 0x4_8000;
/// 128 KiB: the last 32 KiB are a copy of the 32 before, as the processor sees them.
pub const VRAM: usize = RAM_END;
pub const PALETTE: usize = VRAM + 0x2_0000;
pub const OAM: usize = PALETTE + 0x400;
pub const ROM: usize = OAM + 0x400;

/// Offset of regions that have to go the slow way: behind the end of the block.
const SLOW: u32 = 0x4000_0000;

#[derive(Clone, Copy)]
pub struct Region {
    base: u32,
    mask: u32,
    /// Time for one access of up to 16 bits, for one of 32 bits, and for each further one of
    /// 32 bits right behind it.
    pub short: u8,
    pub long: u8,
    pub next_long: u8,
    /// The same for further ones of 16 bits.
    pub next_short: u8,
    /// Reading it stops the prefetch unit.
    pub cartridge: bool,
}

impl Region {
    const fn new(base: usize, mask: u32, short: u8, long: u8) -> Self {
        Self {
            base: base as u32,
            mask,
            short,
            long,
            next_long: long,
            next_short: short,
            cartridge: false,
        }
    }
}

impl Region {
    /// Where an address lies in `memory`, if it does.
    pub fn place(self, address: u32) -> Option<usize> {
        (self.base != SLOW).then(|| self.base as usize + (address & self.mask) as usize)
    }
}

/// All regions; the times of the cartridge's are filled in by `Console::set_wait_states`. An
/// EEPROM lies in the last of them, in front of the cartridge if that is large enough.
pub fn regions(has_eeprom: bool) -> Box<[Region; 256]> {
    let mut regions = Box::new([Region::new(SLOW as usize, 0, 1, 1); 256]);
    regions[2] = Region::new(EWRAM, 0x3_FFFF, 3, 6);
    regions[3] = Region::new(IWRAM, 0x7FFF, 1, 1);
    regions[5] = Region::new(PALETTE, 0x3FF, 1, 2);
    regions[6] = Region::new(VRAM, 0x1_FFFF, 1, 2);
    regions[7] = Region::new(OAM, 0x3FF, 1, 1);
    for region in &mut regions[8..14] {
        *region = Region::new(ROM, 0x1FF_FFFF, 5, 8);
        region.cartridge = true;
    }
    if has_eeprom {
        regions[13].base = SLOW;
    }
    for region in &mut regions[14..16] {
        *region = Region::new(SLOW as usize, 0, 5, 5);
        region.cartridge = true;
    }
    regions
}

impl Console {
    #[inline(always)]
    pub fn region(&self, address: u32) -> Region {
        self.regions[(address >> 24) as usize]
    }

    /// Where an address lies in `memory`; past its end if it does not.
    #[inline(always)]
    fn offset(region: Region, address: u32) -> usize {
        region.base as usize + (address & region.mask) as usize
    }

    /// Where an address lies in RAM.
    #[inline(always)]
    pub fn ram_offset(&self, address: u32) -> Option<usize> {
        let at = Self::offset(self.region(address), address);
        (at < RAM_END).then_some(at)
    }

    /// Where 64 bytes from an address on lie in RAM, unless they start over in the middle.
    #[inline(always)]
    pub fn ram_block(&self, address: u32) -> Option<usize> {
        let region = self.region(address);
        let at = Self::offset(region, address);
        (at < RAM_END && address & region.mask <= region.mask.wrapping_sub(63)).then_some(at)
    }

    #[inline(always)]
    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.memory.get(at..at + N)?.try_into().ok()
    }

    /// LDR's data cycles, including the internal one.
    #[inline(always)]
    pub fn load32(&mut self, address: u32, mut time: Time) -> (u32, Time) {
        let region = self.region(address);
        let value = match self.bytes(Self::offset(region, address & !3)) {
            Some(bytes) => u32::from_le_bytes(bytes),
            None => self.read32_slow(address, time.clock),
        };
        time.clock += u64::from(region.long) + 1;
        let time = self.after_pause(time, region.cartridge);
        (value.rotate_right(8 * (address & 3)), time)
    }

    /// The value is not rotated.
    #[inline(always)]
    pub fn load16(&mut self, address: u32, mut time: Time) -> (u32, Time) {
        let region = self.region(address);
        let value = match self.bytes(Self::offset(region, address & !1)) {
            Some(bytes) => u32::from(u16::from_le_bytes(bytes)),
            None => u32::from(self.read16_slow(address, time.clock)),
        };
        time.clock += u64::from(region.short) + 1;
        (value, self.after_pause(time, region.cartridge))
    }

    #[inline(always)]
    pub fn load8(&mut self, address: u32, mut time: Time) -> (u32, Time) {
        let region = self.region(address);
        let value = match self.memory.get(Self::offset(region, address)) {
            Some(&byte) => u32::from(byte),
            None => u32::from(self.read8_slow(address, time.clock)),
        };
        time.clock += u64::from(region.short) + 1;
        (value, self.after_pause(time, region.cartridge))
    }

    /// What a load gets from plain memory; `None` if it has to go the slow way.
    #[inline(always)]
    pub fn load_fast<const N: usize>(
        &self,
        address: u32,
        mut time: Time,
    ) -> Option<([u8; N], Time)> {
        let region = self.region(address);
        let bytes = self.bytes(Self::offset(region, address & !(N as u32 - 1)))?;
        time.clock += u64::from(if N == 4 { region.long } else { region.short }) + 1;
        Some((bytes, self.after_pause(time, region.cartridge)))
    }

    /// Stores to RAM without code; `None` if it has to go the slow way.
    #[inline(always)]
    pub fn store_fast<const N: usize>(
        &mut self,
        address: u32,
        value: [u8; N],
        mut time: Time,
    ) -> Option<Time> {
        let region = self.region(address);
        let at = Self::offset(region, address & !(N as u32 - 1));
        if self.code.marks.get(at >> MARK_BITS) != Some(&false) {
            return None;
        }
        self.memory.get_mut(at..at + N)?.copy_from_slice(&value);
        time.clock += u64::from(if N == 4 { region.long } else { region.short });
        Some(self.after_pause(time, false))
    }

    /// Writes to RAM; false if the address is somewhere else.
    #[inline(always)]
    pub fn write_ram<const N: usize>(&mut self, at: usize, value: [u8; N]) -> bool {
        if at >= RAM_END {
            return false;
        }
        if let Some(target) = self.memory.get_mut(at..at + N) {
            target.copy_from_slice(&value);
        }
        if self.code.marks.get(at >> MARK_BITS) == Some(&true) {
            self.code.forget(at, N);
        }
        true
    }

    /// After changes to a larger part of RAM.
    pub fn ram_changed(&mut self, at: usize, size: usize) {
        let end = at + size;
        for mark in at >> MARK_BITS..=(end - 1) >> MARK_BITS {
            if self.code.marks[mark] {
                let start = at.max(mark << MARK_BITS);
                self.code
                    .forget(start, end.min((mark + 1) << MARK_BITS) - start);
            }
        }
    }

    #[inline(always)]
    pub fn store32(&mut self, address: u32, value: u32, mut time: Time) -> Time {
        let region = self.region(address);
        let at = Self::offset(region, address & !3);
        if !self.write_ram(at, value.to_le_bytes()) {
            self.write32_slow(address, value, time.clock);
        }
        time.clock += u64::from(region.long);
        self.after_pause(time, region.cartridge)
    }

    #[inline(always)]
    pub fn store16(&mut self, address: u32, value: u32, mut time: Time) -> Time {
        let region = self.region(address);
        let at = Self::offset(region, address & !1);
        if !self.write_ram(at, (value as u16).to_le_bytes()) {
            self.write16_slow(address, value as u16, time.clock);
        }
        time.clock += u64::from(region.short);
        self.after_pause(time, region.cartridge)
    }

    #[inline(always)]
    pub fn store8(&mut self, address: u32, value: u32, mut time: Time) -> Time {
        let region = self.region(address);
        let at = Self::offset(region, address);
        if !self.write_ram(at, [value as u8]) {
            self.write8_slow(address, value as u8, time.clock);
        }
        time.clock += u64::from(region.short);
        self.after_pause(time, region.cartridge)
    }

    // The same without time, for DMA and for the BIOS functions.

    #[inline]
    pub fn read32(&mut self, address: u32, clock: u64) -> u32 {
        let at = Self::offset(self.region(address), address & !3);
        match self.bytes(at) {
            Some(bytes) => u32::from_le_bytes(bytes),
            None => self.read32_slow(address, clock),
        }
    }

    #[inline]
    pub fn read16(&mut self, address: u32, clock: u64) -> u16 {
        let at = Self::offset(self.region(address), address & !1);
        match self.bytes(at) {
            Some(bytes) => u16::from_le_bytes(bytes),
            None => self.read16_slow(address, clock),
        }
    }

    #[inline]
    pub fn read8(&mut self, address: u32, clock: u64) -> u8 {
        let at = Self::offset(self.region(address), address);
        match self.memory.get(at) {
            Some(&byte) => byte,
            None => self.read8_slow(address, clock),
        }
    }

    #[inline]
    pub fn write32(&mut self, address: u32, value: u32, clock: u64) {
        let at = Self::offset(self.region(address), address & !3);
        if !self.write_ram(at, value.to_le_bytes()) {
            self.write32_slow(address, value, clock);
        }
    }

    #[inline]
    pub fn write16(&mut self, address: u32, value: u16, clock: u64) {
        let at = Self::offset(self.region(address), address & !1);
        if !self.write_ram(at, value.to_le_bytes()) {
            self.write16_slow(address, value, clock);
        }
    }

    #[inline]
    pub fn write8(&mut self, address: u32, value: u8, clock: u64) {
        let at = Self::offset(self.region(address), address);
        if !self.write_ram(at, [value]) {
            self.write8_slow(address, value, clock);
        }
    }

    // Opcodes for the decoder.

    pub fn opcode16(&mut self, address: u32) -> u16 {
        let clock = self.time.clock;
        self.read16(address, clock)
    }

    pub fn opcode32(&mut self, address: u32) -> u32 {
        let clock = self.time.clock;
        self.read32(address, clock)
    }

    #[inline(never)]
    fn read32_slow(&mut self, exact: u32, clock: u64) -> u32 {
        let address = exact & !3;
        match address >> 24 {
            0 if address < 0x4000 => self.bios_latch,
            4 => {
                let low = self.read_io(address & 0xFF_FFFF, clock);
                let high = self.read_io(address & 0xFF_FFFF | 2, clock);
                u32::from(low) | u32::from(high) << 16
            }
            8..=13 => {
                let low = self.read16_slow(address, clock);
                u32::from(low) | u32::from(self.read16_slow(address + 2, clock)) << 16
            }
            // An eight-bit bus shows the same byte everywhere.
            14 | 15 => u32::from(self.backup.read(exact)) * 0x0101_0101,
            _ => self.open_bus(),
        }
    }

    #[inline(never)]
    fn read16_slow(&mut self, address: u32, clock: u64) -> u16 {
        let half = 8 * (address & 2);
        match address >> 24 {
            0 if address < 0x4000 => (self.bios_latch >> half) as u16,
            4 => self.read_io(address & 0xFF_FFFE, clock),
            13 if self.backup.is_eeprom_at(address, self.rom_size) => {
                // The next bit is another one, or the chip gets ready.
                self.waiting.until = 0;
                self.backup.read_bit(clock)
            }
            // Beyond the end nobody drives the bus: the address stays on it.
            8..=13 => self
                .bytes(ROM + (address & 0x1FF_FFFE) as usize)
                .map_or((address >> 1) as u16, u16::from_le_bytes),
            14 | 15 => u16::from(self.backup.read(address)) * 0x0101,
            _ => (self.open_bus() >> half) as u16,
        }
    }

    #[inline(never)]
    fn read8_slow(&mut self, address: u32, clock: u64) -> u8 {
        match address >> 24 {
            14 | 15 => self.backup.read(address),
            _ => (self.read16_slow(address & !1, clock) >> (8 * (address & 1))) as u8,
        }
    }

    #[inline(never)]
    fn write32_slow(&mut self, exact: u32, value: u32, clock: u64) {
        let address = exact & !3;
        match address >> 24 {
            4 => self.write_io32(address & 0xFF_FFFF, value, clock),
            5..=7 => {
                let at = Self::offset(self.region(address), address);
                self.write_video(at, value.to_le_bytes(), clock);
            }
            14 | 15 => self.backup.write(exact, (value >> (8 * (exact & 3))) as u8),
            8..=13 => {
                self.write16_slow(address, value as u16, clock);
                self.write16_slow(address + 2, (value >> 16) as u16, clock);
            }
            _ => {}
        }
    }

    #[inline(never)]
    fn write16_slow(&mut self, address: u32, value: u16, clock: u64) {
        match address >> 24 {
            4 => self.write_io(address & 0xFF_FFFE, value, clock),
            5..=7 => {
                let at = Self::offset(self.region(address), address & !1);
                self.write_video(at, value.to_le_bytes(), clock);
            }
            8 if (0xC4..0xCA).contains(&(address & 0x1FF_FFFE)) => {
                self.write_gpio(address & 0xFE, value);
            }
            13 if self.backup.is_eeprom_at(address, self.rom_size) => {
                self.backup.write_bit(value & 1 != 0, clock);
            }
            14 | 15 => self
                .backup
                .write(address, (value >> (8 * (address & 1))) as u8),
            _ => {}
        }
    }

    #[inline(never)]
    fn write8_slow(&mut self, address: u32, value: u8, clock: u64) {
        match address >> 24 {
            4 => self.write_io8(address & 0xFF_FFFF, value, clock),
            // Video memory has no byte writes: palette and backgrounds get the byte twice,
            // sprites nothing.
            5 | 6 => {
                let at = Self::offset(self.region(address), address & !1);
                if at < VRAM + self.ppu.sprite_tiles() || at >= PALETTE {
                    self.write_video(at, [value; 2], clock);
                }
            }
            14 | 15 => self.backup.write(address, value),
            _ => {}
        }
    }

    /// What lies on the bus where no memory answers: the opcode fetched last.
    fn open_bus(&mut self) -> u32 {
        let pc = self.pc();
        if !(2..14).contains(&(pc >> 24)) || pc >> 24 == 4 {
            return 0;
        }
        if self.cpu.thumb {
            let next = u32::from(self.opcode16(pc + 2));
            // The 32-bit memories have fetched the halfword before or after along with it.
            match pc >> 24 {
                3 => {
                    let other = u32::from(self.opcode16(pc));
                    if pc & 2 == 0 {
                        next << 16 | other
                    } else {
                        other << 16 | next
                    }
                }
                _ => next << 16 | next,
            }
        } else {
            self.opcode32(pc + 4)
        }
    }

    /// Takes over WAITCNT: how long the cartridge takes, and how opcodes arrive.
    pub fn set_wait_states(&mut self) {
        const FIRST: [u8; 4] = [4, 3, 2, 8];
        let control = self.wait_control;
        let bits = |at: u32| usize::from(control >> at & 3);
        let slow_next = [2, 4, 8];
        for index in 0..3 {
            let first = FIRST[bits(2 + 3 * index as u32)] + 1;
            let next = if control >> (4 + 3 * index) & 1 != 0 {
                2
            } else {
                slow_next[index] + 1
            };
            for region in &mut self.regions[8 + 2 * index..10 + 2 * index] {
                region.short = first;
                region.next_short = next;
                region.long = first + next;
                region.next_long = 2 * next;
            }
        }
        for region in &mut self.regions[14..16] {
            let wait = FIRST[bits(0)] + 1;
            (region.short, region.long) = (wait, wait);
            (region.next_short, region.next_long) = (wait, wait);
        }
        self.choose_fetch();
    }

    /// Works out how opcodes arrive from where the processor is now.
    pub fn choose_fetch(&mut self) {
        let region = self.region(self.pc());
        let [first, next] = if self.cpu.thumb {
            [region.short, region.next_short]
        } else {
            [region.long, region.next_long]
        }
        .map(u64::from);
        self.fetch.jump = first + next;
        self.fetch.extra = first - next.min(first);
        const NEVER: u64 = 0x1000u64.wrapping_neg();
        let prefetch = region.cartridge && self.wait_control >> 14 & 1 != 0;
        (self.fetch.base, self.fetch.step, self.fetch.gap) = if prefetch {
            // Eight halfwords fit into its buffer.
            let ahead = if self.cpu.thumb { 7 } else { 3 };
            (1, next, [(ahead * next).wrapping_neg(), first])
        } else if region.cartridge {
            (next, 0, [first, first])
        } else {
            (next, 0, [NEVER, NEVER])
        };
    }
}
