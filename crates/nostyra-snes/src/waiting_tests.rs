//! Waiting loops, once skipped and once run instruction by instruction: the program notes
//! where the beam is whenever a wait ends, and both have to note the same.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::cartridge::Cartridge;
use crate::console::Console;

/// LoROM offsets of the interrupt handlers and the routine that notes the beam position.
const NMI: usize = 0x100;
const IRQ: usize = 0x120;
const NOTE: usize = 0x140;
const NOTES: std::ops::Range<usize> = 0x200..0x500;

fn console(chip: u8, parts: &[(usize, &[u8])]) -> Console {
    let mut rom = vec![0u8; 1 << 19];
    let handler = |flag| {
        // PHA, PHX, LDA flag, JSR note, LDA #1, STA $10, PLX, PLA, RTI.
        [
            0x48, 0xDA, 0xAD, flag, 0x42, 0x20, 0x40, 0x81, 0xA9, 1, 0x85, 0x10, 0xFA, 0x68, 0x40,
        ]
    };
    // LDX $11, LDA $2137, LDA $213C, STA $0200,X, LDA $213C, LDA $213D, STA $0300,X,
    // LDA $213D, INC $11, RTS.
    let note = [
        0xA6, 0x11, 0xAD, 0x37, 0x21, 0xAD, 0x3C, 0x21, 0x9D, 0, 2, 0xAD, 0x3C, 0x21, 0xAD, 0x3D,
        0x21, 0x9D, 0, 3, 0xAD, 0x3D, 0x21, 0xE6, 0x11, 0x60,
    ];
    let header = [0x20, chip, 0, 3, 0, 1];
    for (at, bytes) in [
        (NMI, &handler(0x10)[..]),
        (IRQ, &handler(0x11)),
        (NOTE, &note),
        (0x7FD5, &header),
        (0x7FDC, &[0xFF, 0xFF, 0, 0]),
        (0x7FFA, &[0x00, 0x81, 0x00, 0x80, 0x20, 0x81]),
    ]
    .iter()
    .chain(parts)
    {
        rom[*at..at + bytes.len()].copy_from_slice(bytes);
    }
    let mut console = Console::new(&Cartridge::parse(&rom, |_| None).unwrap());
    console.map.wram_mut().fill(0);
    console
}

/// `run_frame`, but no loop is ever recognised as one.
fn run_frame_slowly(console: &mut Console) {
    console.bus.frame_done = false;
    while !console.bus.frame_done {
        console.run_events();
        console.enter_pending_interrupt();
        console.plan_next_event();
        if console.bus.io.nmi_pending {
            console.next_event = console.clock + 1;
        }
        let planned = console.next_event;
        while console.clock < planned {
            console.next_event = console.clock + 1;
            (console.idle.dirty, console.idle.polled) = (true, false);
            console.run_to_event();
            if console.next_event == i32::MIN {
                break; // a register write asks for a new plan
            }
        }
    }
    console.sync_apu();
    console.sync_due_chip();
}

fn compare(mut skipping: Console, mut slow: Console, fewest_notes: usize) {
    for frame in 0..40 {
        skipping.run_frame([0; 2], false);
        run_frame_slowly(&mut slow);
        let notes = [&mut skipping, &mut slow].map(|it| it.map.wram_mut()[..0x500].to_vec());
        assert!(notes[0][NOTES] == notes[1][NOTES], "frame {frame}");
        assert_eq!(skipping.clock, slow.clock, "frame {frame}");
    }
    let notes = &skipping.map.wram_mut()[NOTES];
    let taken = notes.iter().filter(|&&byte| byte != 0).count();
    assert!(taken >= fewest_notes, "only {taken} bytes noted");
}

#[test]
fn waits_for_blanking_and_interrupts_end_on_time() {
    // NMITIMEN: NMI alone, with an IRQ on a line, at a point, and on every line.
    for (interrupts, h) in [(0x80, 0), (0xA0, 0), (0xB0, 40), (0xB0, 250), (0x90, 200)] {
        for hdma in [0, 8] {
            let start = [
                // Channel 3 feeds $2121 from the table at $9000.
                0x9C, 0x30, 0x43, 0xA9, 0x21, 0x8D, 0x31, 0x43, 0x9C, 0x32, 0x43, 0xA9, 0x90, 0x8D,
                0x33, 0x43, 0x9C, 0x34, 0x43, 0xA9, hdma, 0x8D, 0x0C, 0x42,
                // The timer's position, then interrupts on.
                0xA9, h, 0x8D, 0x07, 0x42, 0x9C, 0x08, 0x42, 0xA9, 100, 0x8D, 0x09, 0x42, 0x9C,
                0x0A, 0x42, 0xA9, interrupts, 0x8D, 0x00, 0x42, 0x58, 0x4C, 0x40, 0x80,
            ];
            let waits = [
                0xA5, 0x10, 0xF0, 0xFC, 0x64, 0x10, 0x20, 0x40, 0x81, // LDA $10, BEQ
                0xAD, 0x12, 0x42, 0x10, 0xFB, 0x20, 0x40, 0x81, // LDA $4212, BPL
                0x2C, 0x12, 0x42, 0x30, 0xFB, 0x20, 0x40, 0x81, // BIT $4212, BMI
                0xA5, 0x10, 0x29, 0xFF, 0xF0, 0xFA, 0x64, 0x10, 0x20, 0x40, 0x81, // with AND
                0x4C, 0x40, 0x80,
            ];
            let table = [0x85, 1, 2, 3, 4, 5, 0x20, 6, 0x90, 7, 8, 9, 0x40, 1, 0];
            let make = || console(0, &[(0, &start), (0x40, &waits), (0x1000, &table)]);
            compare(make(), make(), 100);
        }
    }
}

#[test]
fn waits_for_the_superfx_end_on_time() {
    for turns in [3u16, 90, 1200] {
        let [low, high] = turns.to_le_bytes();
        // IWT R12,#turns; IWT R13,#$9006; INC R1; LOOP; NOP; STOP; NOP.
        let program = [0xFC, low, high, 0xFD, 0x06, 0x90, 0xD1, 0x3C, 1, 0, 1];
        let waits: [&[u8]; 3] = [
            &[0xA9, 0x20, 0x2C, 0x30, 0x30, 0xD0, 0xFB], // LDA #$20, BIT $3030, BNE
            &[0xAD, 0x30, 0x30, 0x29, 0x20, 0xD0, 0xF9], // LDA $3030, AND #$20, BNE
            &[0xA9, 0x20, 0x2C, 0x30, 0x30, 0xD0, 0xF9], // not a wait that is known
        ];
        for wait in waits {
            // The GSU owns the ROM meanwhile, so the CPU waits in work RAM: start the chip,
            // wait, count and note, all over again.
            let mut code = vec![0xA9, 0x90, 0x8D, 0x1F, 0x30];
            code.extend(wait);
            code.extend([0x20, 0x40, 0x07, 0x4C, 0x00, 0x07]);
            let make = || {
                let mut console = console(0x13, &[(0, &[0x80, 0xFE]), (0x1000, &program)]);
                for (register, value) in [(0x303A, 0x18), (0x3037, 0x80), (0x3034, 0), (0x301E, 0)]
                {
                    console.write_bus(register, value);
                }
                let note: Vec<u8> = (0..26).map(|i| console.map.peek(0x8140 + i)).collect();
                let ram = console.map.wram_mut();
                ram[0x700..0x700 + code.len()].copy_from_slice(&code);
                ram[0x740..0x740 + note.len()].copy_from_slice(&note);
                console.cpu.pc = 0x700;
                console
            };
            compare(make(), make(), 100);
        }
    }
}
