//! The memory for saved games on the game card: EEPROM, FRAM or flash, on a serial bus.
//!
//! Nothing in a game file says which chip its card had. The length of the addresses that a
//! game sends tells the kind; the size follows from the places it uses. Until then the memory
//! counts as large, so that a save file of any size can be loaded.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

pub const MOST: usize = 1 << 20;
const UNKNOWN: usize = 512 << 10;

/// Games whose chip has been looked up by playing them.
const KNOWN: [([u8; 3], usize); 9] = [
    (*b"ACV", 8 << 10),
    (*b"A2D", 8 << 10),
    (*b"AMC", 256 << 10),
    (*b"AMH", 256 << 10),
    (*b"BO5", 256 << 10),
    (*b"YFE", 256 << 10),
    (*b"VI2", 256 << 10),
    (*b"AZE", 512 << 10),
    (*b"CPU", 512 << 10),
];

/// Commands.
const WRITE_STATUS: u8 = 1;
const PROGRAM: u8 = 2;
const READ: u8 = 3;
const DISABLE_WRITES: u8 = 4;
const READ_STATUS: u8 = 5;
const ENABLE_WRITES: u8 = 6;
/// Writes a page of flash, or the upper half of the smallest EEPROM.
const WRITE_PAGE: u8 = 0x0A;
const READ_FAST: u8 = 0x0B;
const ERASE_SECTOR: u8 = 0xD8;
const ERASE_PAGE: u8 = 0xDB;

const WRITES_ENABLED: u8 = 2;

#[derive(Clone, PartialEq, Debug)]
pub struct Backup {
    data: Box<[u8]>,
    /// In bytes; 0 while nothing is known.
    size: u32,
    /// Bytes in an address: 1, 2 or 3, 0 while unknown.
    width: u8,
    status: u8,
    command: u8,
    /// Bytes since the chip was selected, the command included.
    received: u32,
    address: u32,
    /// The program's own address when it sent the command or the first byte after it.
    sender: u32,
    /// Both came from the same place.
    in_loop: bool,
}

state_fields!(Backup: size, width, status, command, received, address, sender, in_loop);

impl Backup {
    pub fn new(code: &[u8]) -> Self {
        let known = KNOWN.iter().find(|(name, _)| code.starts_with(name));
        let size = known.map_or(0, |&(_, size)| size);
        Self {
            data: vec![0xFF; MOST].into_boxed_slice(),
            size: size as u32,
            width: match size {
                0 => 0,
                0x2000 => 2,
                _ => 3,
            },
            status: 0,
            command: 0,
            received: 0,
            address: 0,
            sender: 0,
            in_loop: false,
        }
    }

    /// The console starts again. The memory stays.
    pub fn reset(&mut self) {
        (self.status, self.command, self.received) = (0, 0, 0);
    }

    pub fn len(&self) -> usize {
        match self.size {
            0 => UNKNOWN,
            size => (size as usize).min(MOST),
        }
    }

    pub fn memory(&mut self) -> &mut [u8] {
        let size = self.len();
        &mut self.data[..size]
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, saved: usize) {
        codec.battery_ram(&mut self.data, saved);
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.size = self.size.min(MOST as u32);
            if self.size != 0 {
                self.size = self.size.next_power_of_two().max(512);
            }
            self.width = self.width.min(3);
        }
    }

    /// The chip is not selected any more: a write begins or a command takes effect.
    pub fn deselect(&mut self) {
        let writes = matches!(
            self.command,
            WRITE_STATUS | PROGRAM | WRITE_PAGE | ERASE_PAGE | ERASE_SECTOR
        );
        if self.received != 0 && writes {
            self.status &= !WRITES_ENABLED;
        }
        self.received = 0;
    }

    /// One byte goes out, one comes back. `sender` is where the program is.
    pub fn exchange(&mut self, value: u8, sender: u32) -> u8 {
        let at = self.received;
        self.received += 1;
        if at == 0 {
            self.command = value;
            self.address = 0;
            self.sender = sender;
            match value {
                ENABLE_WRITES => self.status |= WRITES_ENABLED,
                DISABLE_WRITES => self.status &= !WRITES_ENABLED,
                _ => {}
            }
            return 0xFF;
        }
        match self.command {
            READ_STATUS => {
                // The smallest chips show the unused bits set.
                return self.status | if self.width == 1 { 0xF0 } else { 0 };
            }
            WRITE_STATUS => {
                if at == 1 && self.status & WRITES_ENABLED != 0 {
                    self.status = self.status & 3 | value & 0x8C;
                }
                return 0xFF;
            }
            READ | PROGRAM | READ_FAST | WRITE_PAGE | ERASE_PAGE | ERASE_SECTOR => {}
            _ => return 0xFF,
        }
        if self.width == 0 {
            self.learn_width(at, sender);
        }
        let width = if self.width == 0 {
            3
        } else {
            u32::from(self.width)
        };
        if at <= width {
            self.address = self.address << 8 | u32::from(value);
            if at == width {
                self.begin();
            }
            return 0xFF;
        }
        // A fast read has a byte without meaning after the address.
        if self.command == READ_FAST && width == 3 && at == width + 1 {
            return 0xFF;
        }
        self.pass(value)
    }

    /// Games send command and address in one loop, and the data in another. Others have a
    /// piece of program for every byte, which tells nothing: then it is the usual chip.
    fn learn_width(&mut self, at: u32, sender: u32) {
        let goes_on = self.sender == sender;
        let is_loop = self.in_loop;
        if at == 1 {
            self.in_loop = goes_on;
            self.sender = sender;
            return;
        }
        if goes_on && at <= 3 {
            return;
        }
        let is_unclear = at == 2 && !is_loop;
        self.width = if is_unclear { 2 } else { (at - 1).min(3) as u8 };
        self.size = match self.width {
            1 => 512,
            2 => 8 << 10,
            _ => 256 << 10,
        };
        if !is_unclear {
            self.address &= (1 << (8 * u32::from(self.width))) - 1;
            self.begin();
        }
    }

    /// The address is complete.
    fn begin(&mut self) {
        let small = self.width == 1;
        if small && matches!(self.command, READ_FAST | WRITE_PAGE) {
            self.address |= 0x100;
        }
        let can_erase = self.status & WRITES_ENABLED != 0 && !small;
        let size = match self.command {
            ERASE_PAGE if can_erase => 0x100,
            ERASE_SECTOR if can_erase => 0x1_0000,
            _ => return,
        };
        self.grow();
        let mask = self.len() - 1;
        let first = self.address as usize & mask & !(size - 1);
        let end = (first + size).min(self.len());
        self.data[first..end].fill(0xFF);
    }

    /// A place beyond the end shows that the chip is larger than was thought.
    fn grow(&mut self) {
        let most = match self.width {
            1 => 512,
            2 => 64 << 10,
            _ => MOST as u32,
        };
        while self.address >= self.size && self.size < most {
            // There are none with 16 KiB.
            self.size *= if self.size == 0x2000 { 4 } else { 2 };
        }
    }

    /// A byte of the data itself.
    fn pass(&mut self, value: u8) -> u8 {
        self.grow();
        let len = self.len();
        let at = self.address as usize & (len - 1);
        if matches!(self.command, READ | READ_FAST) {
            self.address = self.address.wrapping_add(1) & 0xFF_FFFF;
            return self.data[at];
        }
        if self.status & WRITES_ENABLED == 0 {
            return 0xFF;
        }
        let page = match len {
            0x200 => 0x10,
            0x2000 => 0x20,
            0x1_0000 => 0x80,
            _ => 0x100,
        };
        // Flash can only clear bits, unless it writes the whole page anew.
        let is_flash = len > 0x2_0000;
        self.data[at] = if is_flash && self.command == PROGRAM {
            self.data[at] & value
        } else {
            value
        };
        let next = self.address.wrapping_add(1) & (page - 1);
        self.address = self.address & !(page - 1) | next;
        0xFF
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends command and address from one place, the data from another.
    fn send(chip: &mut Backup, command: u8, address: &[u8], data: &[u8]) -> Vec<u8> {
        chip.exchange(command, 0x100);
        for &byte in address {
            chip.exchange(byte, 0x100);
        }
        let answer = data.iter().map(|&byte| chip.exchange(byte, 0x200));
        let answer = answer.collect();
        chip.deselect();
        answer
    }

    #[test]
    fn the_length_of_addresses_tells_the_chip() {
        for (address, size) in [(&[0][..], 512), (&[0, 0], 8 << 10), (&[0, 0, 0], 256 << 10)] {
            let mut chip = Backup::new(b"????");
            assert_eq!(chip.len(), UNKNOWN);
            chip.data[1] = 0x42;
            assert_eq!(send(&mut chip, READ, address, &[0; 2]), [0xFF, 0x42]);
            assert_eq!(chip.len(), size);
        }
    }

    #[test]
    fn a_program_without_loops_has_the_usual_chip() {
        let mut chip = Backup::new(b"????");
        chip.data[0x102] = 0x42;
        let sent = [READ, 1, 2, 0].into_iter().enumerate();
        let answer = sent.map(|(at, byte)| chip.exchange(byte, 0x100 + 4 * at as u32));
        assert_eq!(answer.last(), Some(0x42));
        assert_eq!(chip.len(), 8 << 10);
    }

    #[test]
    fn places_beyond_the_end_make_the_chip_larger() {
        let mut chip = Backup::new(b"????");
        send(&mut chip, READ, &[0, 0], &[0]);
        send(&mut chip, READ, &[0x20, 0], &[0]);
        assert_eq!(chip.len(), 32 << 10);
        send(&mut chip, READ, &[0x80, 0], &[0]);
        assert_eq!(chip.len(), 64 << 10);
        let mut chip = Backup::new(b"YFEE");
        send(&mut chip, READ, &[7, 0, 0], &[0]);
        assert_eq!(chip.len(), 512 << 10);
    }

    #[test]
    fn writes_need_permission_and_stay_in_their_page() {
        let mut chip = Backup::new(b"A2DE");
        send(&mut chip, PROGRAM, &[0, 0x1F], &[1, 2]);
        assert_eq!(chip.data[..0x20], [0xFF; 0x20]);
        send(&mut chip, ENABLE_WRITES, &[], &[]);
        send(&mut chip, PROGRAM, &[0, 0x1F], &[1, 2]);
        assert_eq!(
            (chip.data[0x1F], chip.data[0], chip.data[0x20]),
            (1, 2, 0xFF)
        );
        assert_eq!(send(&mut chip, READ_STATUS, &[], &[0]), [0]);
    }

    #[test]
    fn flash_is_erased_before_it_is_programmed() {
        let mut chip = Backup::new(b"YFEE");
        let write = |chip: &mut Backup, command, data: &[u8]| {
            send(chip, ENABLE_WRITES, &[], &[]);
            send(chip, command, &[0, 1, 0], data);
        };
        write(&mut chip, PROGRAM, &[0xF0]);
        write(&mut chip, PROGRAM, &[0x3C]);
        assert_eq!(chip.data[0x100], 0x30);
        write(&mut chip, WRITE_PAGE, &[0x3C]);
        assert_eq!(chip.data[0x100], 0x3C);
        write(&mut chip, ERASE_PAGE, &[]);
        assert_eq!(chip.data[0x100], 0xFF);
    }
}
