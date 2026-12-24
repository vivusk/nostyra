//! 2600 cartridges: ROM, sometimes RAM, and the chip that switches banks.
//!
//! The console's cartridge port has 12 address lines and no write line. Banks are switched by
//! touching certain addresses, and RAM has separate addresses for reading and writing.

#[cfg(test)]
mod cart_tests;
pub mod detect;
pub mod dpc;
mod evidence;
mod schemes;

use dpc::Dpc;
pub use schemes::Scheme;

/// The 4 KiB the processor sees are mapped in pages of this size.
const PAGE: usize = 0x80;
const PAGES: usize = 0x1000 / PAGE;
const PAGE_BITS: u32 = PAGE.trailing_zeros();

/// Marks a page in which touching some address does something. The rest of the entry is where
/// the page's bytes are.
const SPECIAL: u32 = 1 << 31;

pub struct Cart {
    pub scheme: Scheme,
    /// RAM, then ROM, then a few bytes so that three can always be read at once.
    memory: Vec<u8>,
    ram_size: usize,
    rom_size: usize,
    pages: [u32; PAGES],
    /// Banks as the scheme likes to count them.
    pub banks: [u16; 4],
    /// Accesses outside the cartridge's addresses matter, too.
    pub snoops: bool,
    /// The last access was one after which the next byte on the bus picks the bank (FE).
    pub watching: bool,
    /// Something in the cartridge is not as it was, even if the program only read.
    pub changed: bool,
    pub dpc: Option<Box<Dpc>>,
}

impl Cart {
    pub fn new(rom: &[u8], scheme: Scheme) -> Self {
        let ram_size = scheme.ram_size();
        let mut memory = vec![0; ram_size];
        memory.extend_from_slice(scheme.program(rom));
        let rom_size = memory.len() - ram_size;
        memory.extend([0; 4]);
        let mut cart = Self {
            scheme,
            memory,
            ram_size,
            rom_size,
            pages: [0; PAGES],
            banks: scheme.first_banks(rom_size),
            snoops: scheme.snoops(),
            watching: false,
            changed: false,
            dpc: (scheme == Scheme::Dpc).then(|| Box::new(Dpc::new(rom))),
        };
        cart.map();
        cart
    }

    pub fn reset(&mut self) {
        self.banks = self.scheme.first_banks(self.rom_size);
        self.watching = false;
        self.map();
    }

    pub fn ram(&mut self) -> &mut [u8] {
        &mut self.memory[..self.ram_size]
    }

    /// Shows `size` bytes of ROM from `offset` on at `address`.
    fn map_rom(&mut self, address: usize, size: usize, offset: usize) {
        for at in (0..size).step_by(PAGE) {
            let place = self.ram_size + (offset + at) % self.rom_size;
            self.pages[(address + at) / PAGE] = place as u32;
        }
    }

    /// Shows RAM where it is read; the scheme takes care of writes. `write_at` is where the
    /// same bytes are written.
    fn map_ram(&mut self, read_at: usize, write_at: usize, size: usize, offset: usize) {
        for at in (0..size).step_by(PAGE) {
            let place = ((offset + at) % self.ram_size.max(1)) as u32;
            self.pages[(read_at + at) / PAGE] = place;
            self.pages[(write_at + at) / PAGE] = place | SPECIAL;
        }
    }

    fn mark_special(&mut self, address: usize) {
        self.pages[(address & 0xFFF) / PAGE] |= SPECIAL;
    }

    #[inline(always)]
    fn page(&self, address: u16) -> (u32, usize) {
        let page = self.pages[usize::from(address & 0xFFF) >> PAGE_BITS];
        let at = (page & !SPECIAL) as usize + usize::from(address) % PAGE;
        (page, at)
    }

    /// The byte at an address, without anything noticing.
    pub fn peek(&self, address: u16) -> u8 {
        self.memory[self.page(address).1]
    }

    #[inline(always)]
    pub fn read(&mut self, address: u16) -> u8 {
        let (page, at) = self.page(address);
        if page & SPECIAL != 0 {
            return self.touch(address & 0xFFF, None);
        }
        self.memory[at]
    }

    #[inline(always)]
    pub fn write(&mut self, address: u16, value: u8) {
        // The chip in Pitfall II notices every write.
        if self.page(address).0 & SPECIAL != 0 || self.dpc.is_some() {
            self.touch(address & 0xFFF, Some(value));
        }
    }

    /// Three bytes of program, the first lowest.
    #[inline(always)]
    pub fn code(&mut self, pc: u16) -> u32 {
        let (page, at) = self.page(pc);
        if page & SPECIAL == 0 && usize::from(pc) % PAGE <= PAGE - 3 {
            if let Some(bytes) = self.memory.get(at..at + 4) {
                return u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
            }
        }
        self.careful_code(pc)
    }

    /// Reads only the bytes that the instruction has: the others could switch a bank.
    #[cold]
    fn careful_code(&mut self, pc: u16) -> u32 {
        let opcode = self.read(pc);
        let mut code = u32::from(opcode);
        // The processor reads the byte after an opcode even if it does not need one.
        for i in 1..u16::from(length(opcode).max(2)) {
            let address = pc.wrapping_add(i);
            if address & 0x1000 != 0 {
                code |= u32::from(self.read(address)) << (8 * i);
            }
        }
        code
    }

    /// An access to a page where something may happen. Returns the byte read.
    fn touch(&mut self, address: u16, value: Option<u8>) -> u8 {
        if let Some(dpc) = &mut self.dpc {
            self.changed = true;
            if address < 0x80 {
                return dpc.touch(address, value);
            }
            if value.is_some() || address >= 0xFC0 {
                dpc.step_random();
            }
        }
        if let Some(at) = self.scheme.ram_written_at(address, &self.banks) {
            let at = at % self.ram_size.max(1);
            if let Some(value) = value {
                self.memory[at] = value;
            }
            return self.memory[at];
        }
        let before = self.banks;
        self.scheme.switch(address, value, &mut self.banks);
        if self.banks != before {
            self.changed = true;
            self.map();
        }
        // The new bank is already there when the byte is read.
        self.peek(address)
    }

    /// An access to an address outside the cartridge.
    #[cold]
    pub fn snoop(&mut self, address: u16, value: Option<u8>) {
        let before = self.banks;
        self.scheme.snoop(address, value, &mut self.banks);
        if self.scheme == Scheme::Fe {
            self.watching = address & 0x1FFF == 0x01FE;
        }
        if self.banks != before {
            self.changed = true;
            self.map();
        }
    }

    /// The byte on the bus after an access to the address that FE cartridges watch.
    #[cold]
    pub fn see(&mut self, value: u8) {
        self.watching = false;
        self.changed = true;
        self.banks[0] = u16::from(value & 0x20 == 0);
        self.map();
    }

    /// Brings what a damaged state may hold into range.
    pub fn repair(&mut self) {
        if let Some(dpc) = &mut self.dpc {
            dpc.repair();
        }
        // Programs select banks with a byte at most.
        self.banks = self.banks.map(|bank| bank & 0xFF);
        self.map();
    }
}

/// Bytes in an instruction.
pub fn length(opcode: u8) -> u8 {
    match opcode {
        0x20 => 3,
        0x00 | 0x40 | 0x60 => 1,
        _ => match opcode & 0x1F {
            0x00..=0x07 | 0x09 | 0x0B | 0x10..=0x17 => match opcode & 0x1F {
                // The columns of halts are one byte long but for the loads and NOPs in 0x82.
                0x12 => 1,
                0x02 if opcode < 0x80 => 1,
                _ => 2,
            },
            0x08 | 0x0A | 0x18 | 0x1A => 1,
            _ => 3,
        },
    }
}
