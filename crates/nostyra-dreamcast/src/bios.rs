//! What the console's BIOS does for programs, written anew. Memory holds the addresses of
//! its functions, and at each of those lies one word that calls [`serve`].

use crate::asic::normal;
use crate::bus::Bus;
use crate::cpu::{sr, Cpu};
use crate::decode::SERVICE;
use crate::gdrom::progress;
use crate::memory::Memory;
use crate::music::status;

/// Where programs find the addresses of the functions, and which those are.
const VECTORS: [u32; 5] = [0xB0, 0xB4, 0xB8, 0xBC, 0xE0];
const FUNCTIONS: u32 = 0x8C00_1000;
/// Where exceptions go until a program has its own place for them.
const EXCEPTIONS: [u32; 3] = [0x100, 0x400, 0x600];
/// The boot code of every disc sets the stack and VBR to this address before it starts the
/// program. Some programs keep that stack, and use the end of memory for something else.
const STACK_AT: u32 = 0x8C00_F400;
/// The head of the disc, and the program.
pub const HEAD_AT: u32 = 0x8C00_8000;
pub const PROGRAM_AT: u32 = 0x8C01_0000;
/// Parts of the settings memory: start and size.
const PARTS: [[u32; 2]; 5] = [
    [0x1_A000, 0x2000],
    [0x1_8000, 0x2000],
    [0x1_C000, 0x4000],
    [0x1_0000, 0x8000],
    [0, 0x1_0000],
];
/// Where the machine's name and region are in main memory.
const IDENTITY_AT: u32 = 0x8C00_0068;

/// Settings of a new console from a region: `J`, `U` or `E`.
pub fn new_settings(region: u8) -> Vec<u8> {
    let mut flash = vec![0xFF; 0x2_0000];
    // Region, language, and the kind of television.
    let kind: &[u8; 5] = match region {
        b'J' => b"00000",
        b'E' => b"00211",
        _ => b"00110",
    };
    for copy in [0x1_A000, 0x1_A0A0] {
        flash[copy..copy + 5].copy_from_slice(kind);
        flash[copy + 5..copy + 16].copy_from_slice(b"Dreamcast  ");
        flash[copy + 0x56..copy + 0x5E].copy_from_slice(b"NOSTYRA0");
    }
    flash
}

/// Puts the BIOS into memory and the processor to the start of the program.
pub fn start(cpu: &mut Cpu, memory: &mut Memory<'_>, flash: &[u8]) {
    for vector in VECTORS {
        let function = FUNCTIONS + vector;
        memory.write32(0x8C00_0000 + vector, function);
        memory.write(function, &SERVICE.to_le_bytes());
    }
    for exception in EXCEPTIONS {
        // RTE and NOP.
        memory.write(STACK_AT + exception, &[0x2B, 0, 9, 0]);
    }
    write_identity(memory, flash);
    cpu.set_status(sr::PRIVILEGED | 15 << sr::MASK_AT);
    cpu.vbr = STACK_AT;
    cpu.gbr = 0x8C00_0000;
    cpu.r[15] = STACK_AT;
    cpu.pr = FUNCTIONS + 0xE0;
    cpu.pc = PROGRAM_AT;
}

/// The program is over, or there is none: from now on the menu runs.
pub fn enter_menu(cpu: &mut Cpu) {
    cpu.pc = FUNCTIONS + 0xE0;
    cpu.r[4] = 1;
}

/// Name of the machine, then the five signs for its region.
fn write_identity(memory: &mut Memory<'_>, flash: &[u8]) -> bool {
    let name = flash.get(0x1_A056..0x1_A05E).unwrap_or(&[0; 8]);
    let kind = flash.get(0x1_A000..0x1_A005).unwrap_or(&[0; 5]);
    memory.write(IDENTITY_AT, name) | memory.write(IDENTITY_AT + 8, kind)
}

/// Runs the function that the processor has jumped to, and goes back.
pub fn serve(cpu: &mut Cpu, mut memory: Memory<'_>, bus: &mut Bus) {
    let which = cpu.pc & 0xFFF;
    let [a, b, c, function] = [cpu.r[4], cpu.r[5], cpu.r[6], cpu.r[7]];
    cpu.pc = cpu.pr;
    // Whatever it does takes a moment.
    bus.now += 400;
    cpu.r[0] = match which {
        0xB0 => match function {
            0 => {
                let has_changed = write_identity(&mut memory, &bus.flash);
                bus.code_changed(has_changed);
                0
            }
            3 => IDENTITY_AT,
            _ => u32::MAX,
        },
        0xB4 => {
            bus.messages
                .note(|| "the font of the BIOS is wanted".into());
            match cpu.r[1] {
                0 => 0xA010_0020,
                _ => 0,
            }
        }
        0xB8 => serve_settings(bus, &mut memory, function, [a, b, c]),
        0xBC if c == 0 && function == 5 => {
            // The program has noticed the end of a transfer. It wants a function of its own
            // to be called, if it names one.
            bus.asic.normal &= !(1 << normal::DRIVE_DMA);
            if a != 0 {
                cpu.pc = a;
                cpu.r[4] = b;
            }
            0
        }
        0xBC if c == 0 => serve_drive(bus, memory, function, a, b),
        0xBC => 0,
        0xE0 if a == 2 => {
            let head = bus.drive.discs.disc().map(|disc| &disc.head[..]);
            let (answer, has_changed) = check_disc(head, &mut memory);
            bus.code_changed(has_changed);
            answer
        }
        // The menu of the console, from which nothing comes back. There, the user could only
        // start the disc again, or another one.
        0xE0 => {
            bus.messages.note(|| format!("the program ends: {a:X}"));
            bus.is_over = true;
            enter_menu(cpu);
            0
        }
        _ => {
            bus.messages
                .note(|| format!("no BIOS function at {which:X}"));
            0
        }
    };
}

/// A game with several discs wants to know which one is in the drive. It finds the first
/// lines of that disc's head after those of the disc that it was started from. Without a disc,
/// it asks again.
fn check_disc(head: Option<&[u8]>, memory: &mut Memory<'_>) -> (u32, bool) {
    match head.and_then(|head| head.get(..0x100)) {
        Some(lines) => (0, memory.write(HEAD_AT + 0x100, lines)),
        None => (u32::MAX, false),
    }
}

fn serve_settings(
    bus: &mut Bus,
    memory: &mut Memory<'_>,
    function: u32,
    [a, b, count]: [u32; 3],
) -> u32 {
    let start = a as usize & 0x1_FFFF;
    let count = count.min(0x2_0000 - start as u32);
    let bytes = start..start + count as usize;
    match function {
        0 => {
            let Some(part) = PARTS.get(a as usize) else {
                return u32::MAX;
            };
            let has_changed = memory.write32(b, part[0]) | memory.write32(b + 4, part[1]);
            bus.code_changed(has_changed);
            0
        }
        1 => {
            let has_changed = memory.write(b, bus.flash.get(bytes).unwrap_or_default());
            bus.code_changed(has_changed);
            count
        }
        2 => {
            // Bits can only be cleared one by one.
            let mut data = vec![0; count as usize];
            memory.read(b, &mut data);
            for (old, new) in bus.flash.iter_mut().skip(start).zip(&data) {
                *old &= new;
            }
            count
        }
        3 => {
            let part = PARTS.iter().find(|part| part[0] as usize == start);
            let Some(&[start, size]) = part else {
                return u32::MAX;
            };
            let bytes = start as usize..(start + size) as usize;
            if let Some(part) = bus.flash.get_mut(bytes) {
                part.fill(0xFF);
            }
            0
        }
        _ => u32::MAX,
    }
}

/// What programs ask of the drive.
pub fn serve_drive(bus: &mut Bus, mut memory: Memory<'_>, function: u32, a: u32, b: u32) -> u32 {
    match function {
        0 => {
            let parameters = if b == 0 {
                [0; 4]
            } else {
                [0, 4, 8, 12].map(|offset| memory.read32(b.wrapping_add(offset)))
            };
            bus.request_drive(a, parameters)
        }
        1 => {
            let is_known = a == bus.drive.request;
            let answer = if is_known {
                bus.drive.progress
            } else {
                progress::NONE
            };
            let mut has_changed = false;
            for (i, result) in (0..).zip(bus.drive.results) {
                has_changed |= memory.write32(b.wrapping_add(i * 4), result);
            }
            bus.code_changed(has_changed);
            // It is said only once.
            if is_known && matches!(answer, progress::DONE | progress::FAILED) {
                bus.drive.progress = progress::NONE;
            }
            answer
        }
        2 => {
            bus.serve_drive();
            0
        }
        3 | 9 => {
            bus.stop_drive();
            0
        }
        4 => {
            let kind = bus.disc_kind();
            let status = match (kind, bus.drive.progress) {
                (0, _) => bus.drive_status(),
                (_, progress::RUNNING) => 0,
                _ if bus.drive.player.status == status::PLAYS => 3,
                _ => 1,
            };
            let has_changed = memory.write32(a, status) | memory.write32(a.wrapping_add(4), kind);
            bus.code_changed(has_changed);
            0
        }
        6 => {
            let [target, size] = [0, 4].map(|offset| memory.read32(b.wrapping_add(offset)));
            if bus.take_stream(memory, target, size) {
                0
            } else {
                u32::MAX
            }
        }
        7 => {
            let has_changed = memory.write32(b, 0);
            bus.code_changed(has_changed);
            0
        }
        8 => {
            bus.abort_drive(a);
            0
        }
        10 => {
            // Sectors always have 2048 bytes: asked for how they are, that is the answer.
            if memory.read32(a) != 0 {
                let mut has_changed = false;
                for (offset, value) in [(4, 0x2000), (8, 0x400), (12, 2048)] {
                    has_changed |= memory.write32(a.wrapping_add(offset), value);
                }
                bus.code_changed(has_changed);
            }
            0
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryBox;

    #[test]
    fn a_program_finds_out_which_disc_is_in_the_drive() {
        let mut memory = MemoryBox::new();
        let mut memory = memory.parts();
        assert_eq!(check_disc(None, &mut memory).0, u32::MAX);
        assert_eq!(check_disc(Some(&[7; 0x8000]), &mut memory).0, 0);
        let mut around = [0; 0x102];
        memory.read(HEAD_AT + 0xFF, &mut around);
        assert_eq!(
            (around[0], around[1], around[0x100], around[0x101]),
            (0, 7, 7, 0)
        );
    }
}
