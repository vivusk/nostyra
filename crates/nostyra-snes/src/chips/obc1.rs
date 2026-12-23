//! OBC1: a small sprite table helper. It is pure logic over the cartridge RAM, so all its
//! state lives there.

use crate::memory_map::{MemoryMap, PAGE, SRAM_AT};

/// $6000-$7FFF in the system banks goes through the register path.
pub fn map_pages(map: &mut MemoryMap) {
    for bank in (0..0x40).chain(0x80..0xC0) {
        map.unmap_page(bank * 16 + 0x6000 / PAGE);
        map.unmap_page(bank * 16 + 0x7000 / PAGE);
    }
}

/// Where a register access lands in RAM, and the shift of a 2-bit field if it is one.
fn target(map: &MemoryMap, offset: u16) -> Option<(usize, Option<u32>)> {
    if !(0x6000..0x8000).contains(&offset) {
        return None;
    }
    let ram = |at: usize| usize::from(map.data[SRAM_AT + at]);
    let table = if ram(0x1FF5) & 1 != 0 { 0x1800 } else { 0x1C00 };
    let entry = ram(0x1FF6) & 0x7F;
    Some(match offset {
        0x7FF0..=0x7FF3 => (table + entry * 4 + usize::from(offset & 3), None),
        0x7FF4 => (table + 0x200 + entry / 4, Some((entry as u32 & 3) * 2)),
        _ => (usize::from(offset & 0x1FFF), None),
    })
}

pub fn read(map: &MemoryMap, offset: u16) -> Option<u8> {
    target(map, offset).map(|(at, _)| map.data[SRAM_AT + at])
}

pub fn write(map: &mut MemoryMap, offset: u16, value: u8) -> bool {
    let Some((at, field)) = target(map, offset) else {
        return false;
    };
    let cell = &mut map.data[SRAM_AT + at];
    *cell = match field {
        Some(shift) => *cell & !(3 << shift) | (value & 3) << shift,
        None => value,
    };
    true
}
