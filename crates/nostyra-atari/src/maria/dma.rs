//! Fetching a line: the chip stops the processor, goes through the list of objects of the
//! zone and puts their pixels into the line that will be shown next.

use crate::cart7800::Memory;

/// Pixels of a line, two bits of colour and three of palette each. In the finer modes each is
/// two pixels that share the palette.
pub const CELLS: usize = 160;
/// Places on a line that objects can be put at; most of the rest is never shown.
const PLACES: usize = 256;

/// A line with room for four cells more.
pub type Line = [u8; PLACES + 4];

/// Clocks for the parts of a fetch, from the table of DMA costs in the 7800 Software Guide.
pub mod cost {
    /// Start-up, and shutdown: 16 together, and 24 in the last line of a zone.
    pub const BEGIN: i32 = 8;
    pub const SHORT_HEADER: i32 = 8;
    pub const LONG_HEADER: i32 = 10;
    pub const BYTE: i32 = 3;
    pub const END: i32 = 8;
    /// The next zone's entry in the list of lists is read, too.
    pub const END_OF_ZONE: i32 = 16;
    /// Once in a frame, for the first zone's entry.
    pub const BEGIN_PICTURE: i32 = 8;
    /// The line is over: whatever is missing stays away.
    pub const MOST: i32 = crate::maria::LINE - crate::maria::FETCH;
}

/// Four cells of two bits from a byte, and which of them are not 0.
static FOUR_CELLS: [(u32, u32); 256] = {
    let mut table = [(0, 0); 256];
    let mut byte = 0;
    while byte < 256 {
        let mut cell = 0;
        while cell < 4 {
            let bits = byte as u32 >> (6 - 2 * cell) & 3;
            table[byte].0 |= bits << (8 * cell);
            if bits != 0 {
                table[byte].1 |= 0xFF << (8 * cell);
            }
            cell += 1;
        }
        byte += 1;
    }
    table
};

/// The same for two cells that bring the lower half of their palette along.
static TWO_CELLS: [(u32, u32); 256] = two_cells(false);
/// In read mode 2 that half is colour as well, and hides what is below just like it.
static TWO_CELLS_OF_PAIRS: [(u32, u32); 256] = two_cells(true);

const fn two_cells(palette_hides: bool) -> [(u32, u32); 256] {
    let mut table = [(0, 0); 256];
    let mut byte = 0;
    while byte < 256 {
        let mut cell = 0;
        while cell < 2 {
            let color = byte as u32 >> (6 - 2 * cell) & 3;
            let palette = byte as u32 >> (2 - 2 * cell) & 3;
            table[byte].0 |= (palette << 2 | color) << (8 * cell);
            if color != 0 || palette_hides && palette != 0 {
                table[byte].1 |= 0xFF << (8 * cell);
            }
            cell += 1;
        }
        byte += 1;
    }
    table
}

/// An object: a strip of bytes, or of characters that stand for bytes.
struct Object {
    address: u16,
    bytes: i32,
    palette: u8,
    place: u8,
    characters: bool,
}

/// The zone that is being fetched, and the registers that matter for it.
#[derive(Clone, Copy, Default)]
pub struct Zone {
    /// CTRL.
    pub control: u8,
    /// CHARBASE: the page of the characters' last line.
    pub characters: u8,
    /// The list of objects, and how many lines come after the current one.
    pub list: u16,
    pub lines_left: u8,
    /// Bits 5 and 6 of the zone's entry: what holes it has.
    pub holes: u8,
    /// Bytes hold two cells, not four. Long headers set that for all objects from there on.
    pub fine: bool,
}

impl Zone {
    /// Fetches a line of the zone and returns for how many clocks the processor stands still.
    /// Without `line` only the time passes.
    pub fn fetch(&mut self, memory: &Memory, mut line: Option<&mut Line>) -> i32 {
        let mut clocks = cost::BEGIN;
        let mut at = self.list;
        let bytes_per_character = if self.control & super::WIDE_CHARACTERS != 0 {
            2
        } else {
            1
        };
        // A list without an end would go on for ever, but not a line.
        while clocks < cost::MOST {
            let header = memory.read_four(at).to_le_bytes();
            let [low, mode, high, last] = header;
            if mode & 0x5F == 0 {
                break;
            }
            let object = if mode & 0x1F == 0 {
                self.fine = mode & 0x80 != 0;
                clocks += cost::LONG_HEADER;
                let place = memory.read(at.wrapping_add(4));
                at = at.wrapping_add(5);
                Object {
                    address: u16::from_le_bytes([low, high]),
                    bytes: 32 - i32::from(last & 0x1F),
                    palette: last >> 5,
                    place,
                    characters: mode & 0x20 != 0,
                }
            } else {
                clocks += cost::SHORT_HEADER;
                at = at.wrapping_add(4);
                Object {
                    address: u16::from_le_bytes([low, high]),
                    bytes: 32 - i32::from(mode & 0x1F),
                    palette: mode >> 5,
                    place: last,
                    characters: false,
                }
            };
            clocks += cost::BYTE
                * object.bytes
                * if object.characters {
                    1 + bytes_per_character
                } else {
                    1
                };
            if let Some(line) = line.as_deref_mut() {
                if object.characters {
                    self.put_characters(memory, line, &object, bytes_per_character);
                } else {
                    self.put_bytes(memory, line, &object);
                }
            }
        }
        let end = if self.lines_left == 0 {
            cost::END_OF_ZONE
        } else {
            cost::END
        };
        // The processor goes on with the next of its own cycles, four clocks each.
        ((clocks + end + 3) & !3).min(cost::MOST & !3)
    }

    /// Graphics are laid out so that each line of a zone is 256 bytes before the last.
    #[inline(always)]
    fn graphics(&self, memory: &Memory, address: u16) -> u8 {
        if self.holes != 0 && self.is_hole(address) {
            0
        } else {
            memory.read(address)
        }
    }

    /// Zones can take every other 4 or 2 KiB of the cartridge for zeros.
    fn is_hole(&self, address: u16) -> bool {
        self.holes & 0x40 != 0 && address & 0x9000 == 0x9000
            || self.holes & 0x20 != 0 && address & 0x8800 == 0x8800
    }

    #[inline]
    fn put_bytes(&self, memory: &Memory, line: &mut Line, object: &Object) {
        let first = object.address.wrapping_add(u16::from(self.lines_left) << 8);
        let mut pen = Pen::new(self, object);
        for i in 0..object.bytes as u16 {
            pen.put(line, self.graphics(memory, first.wrapping_add(i)));
        }
    }

    #[inline]
    fn put_characters(&self, memory: &Memory, line: &mut Line, object: &Object, bytes: i32) {
        let page = self.characters.wrapping_add(self.lines_left);
        let mut pen = Pen::new(self, object);
        for i in 0..object.bytes as u16 {
            let character = memory.read(object.address.wrapping_add(i));
            let address = u16::from_le_bytes([character, page]);
            pen.put(line, self.graphics(memory, address));
            if bytes == 2 {
                pen.put(line, self.graphics(memory, address.wrapping_add(1)));
            }
        }
    }
}

/// Puts one byte's cells after the other.
struct Pen {
    place: u8,
    palette: u32,
    fine: bool,
    /// The palette's lower bits belong to the colours.
    pairs: bool,
    /// Colour 0 hides what is below.
    opaque: bool,
}

impl Pen {
    fn new(zone: &Zone, object: &Object) -> Self {
        let palette = if zone.fine {
            object.palette & 4
        } else {
            object.palette
        };
        Self {
            place: object.place,
            palette: u32::from(palette) * 0x0404_0404,
            fine: zone.fine,
            pairs: zone.control & super::READ_MODE == 2,
            opaque: zone.control & super::OPAQUE != 0,
        }
    }

    #[inline(always)]
    fn put(&mut self, line: &mut Line, byte: u8) {
        let ((cells, mut mask), count) = if self.fine {
            let cells = if self.pairs {
                &TWO_CELLS_OF_PAIRS
            } else {
                &TWO_CELLS
            };
            (cells[usize::from(byte)], 2)
        } else {
            (FOUR_CELLS[usize::from(byte)], 4)
        };
        if self.opaque {
            mask = if self.fine { 0xFFFF } else { !0 };
        }
        let at = usize::from(self.place);
        self.place = self.place.wrapping_add(count);
        if mask == 0 {
            return;
        }
        if let Some(place) = line.get_mut(at..at + 4) {
            let old = u32::from_le_bytes([place[0], place[1], place[2], place[3]]);
            let new = old & !mask | (cells | self.palette) & mask;
            place.copy_from_slice(&new.to_le_bytes());
        }
        if at > PLACES - 4 {
            // Around the end to the left edge.
            for spilled in PLACES..PLACES + 4 {
                if spilled - at < usize::from(count) && mask >> (8 * (spilled - at)) & 1 != 0 {
                    line[spilled - PLACES] = line[spilled];
                }
            }
        }
    }
}
