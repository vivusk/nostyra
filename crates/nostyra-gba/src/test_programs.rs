//! Small programs for tests.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::memory::{ROM, VRAM};

const CODE: usize = 0xC0;

/// A cartridge with this ARM code; `mark` names its backup memory.
pub fn cartridge(mark: &[u8], code: &[u32]) -> Vec<u8> {
    let mut rom = vec![0; CODE];
    // B 0x80000C0.
    rom[..4].copy_from_slice(&0xEA00_002E_u32.to_le_bytes());
    rom.extend(code.iter().flat_map(|word| word.to_le_bytes()));
    rom.extend(mark);
    rom.resize(rom.len().next_multiple_of(0x1000), 0);
    rom
}

pub fn console(mark: &[u8], code: &[u32]) -> Console {
    Console::new(&Cartridge::parse(&cartridge(mark, code)).unwrap())
}

/// B to itself.
pub const STOP: u32 = 0xEAFF_FFFE;

/// `register = value`: LDR register,[PC]; B over the word.
pub fn set(register: u32, value: u32) -> [u32; 3] {
    [0xE59F_0000 | register << 12, 0xEA00_0000, value]
}

/// Runs code with all shortcuts and without any.
pub fn both_ways(code: &[u32], frames: u32) -> [Console; 2] {
    [false, true].map(|plain| {
        let mut console = console(b"", code);
        console.waiting.no_shortcuts = plain;
        for _ in 0..frames {
            console.run_frame(0, true);
        }
        console
    })
}

/// A word of external RAM.
pub fn word(console: &mut Console, at: u32) -> u32 {
    let clock = console.time.clock;
    console.read32(0x0200_0000 + at, clock)
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// How many random programs to try: `NOSTYRA_GBA_SEEDS`, or what takes a few seconds.
pub fn seeds() -> std::ops::Range<u32> {
    let usual = if cfg!(debug_assertions) { 24 } else { 1500 };
    let wanted = std::env::var("NOSTYRA_GBA_SEEDS").map(|count| count.parse().unwrap());
    0..wanted.unwrap_or(usual)
}

pub struct Random(pub u32);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0.rotate_right(13) ^ self.0
    }

    pub fn below(&mut self, limit: u32) -> u32 {
        (self.next() >> 4) % limit
    }
}

/// Where programs lie in memory.
const ORIGIN: u32 = 0x0800_00C0;
/// Thumb routines in RAM and in video memory that the program changes while it runs.
const ROUTINES: [u32; 2] = [0x0300_0800, 0x0601_7F00];
const ROUTINE_LENGTH: u32 = 16;
/// An ARM routine in RAM that waits for a line. It counts its rounds in memory if the opcode
/// at `CHOICE` is a store.
const WAITING: u32 = 0x0300_0900;
const CHOICE: u32 = WAITING + 8;
const STORE: u32 = 0xE588_7600; // STR R7,[R8,#0x600]
const NOTHING: u32 = 0xE1A0_0000;
/// Where loops count, from R8.
const COUNTER: u32 = 0x604;

const ALWAYS: u32 = 14 << 28;

/// Builds random programs that never leave the ground they know. R0 to R7 hold anything,
/// R8 to R12 the addresses of memories, R13 a stack in RAM.
struct Writer<'a> {
    random: &'a mut Random,
    /// Of the video registers, only the strength of the colour effects changes.
    is_calm: bool,
    code: Vec<u32>,
}

impl Writer<'_> {
    fn address(&self) -> u32 {
        ORIGIN + 4 * self.code.len() as u32
    }

    fn set(&mut self, register: u32, value: u32) {
        self.code.extend(set(register, value));
    }

    /// For DISPCNT: most layers on, seldom windows, and no blank picture.
    fn control(&mut self) -> u32 {
        let windows = if self.random.below(4) == 0 { 0xE000 } else { 0 };
        self.random.below(6) | self.random.next() & (0x1F78 | windows) | 0x1300
    }

    fn low(&mut self) -> u32 {
        self.random.below(8)
    }

    /// STRH or LDRH `register`,[`base`,#`place`].
    fn halfword(&mut self, loads: bool, register: u32, base: u32, place: u32) {
        let split = (place & 0xF0) << 4 | place & 15;
        self.code.push(
            ALWAYS | 0x01C0_00B0 | u32::from(loads) << 20 | base << 16 | register << 12 | split,
        );
    }

    /// Writes a word to an address.
    fn write(&mut self, address: u32, value: u32) {
        self.set(6, address);
        self.set(7, value);
        self.code.push(ALWAYS | 0x0586_7000);
    }

    fn call(&mut self, address: u32) {
        self.set(6, address);
        // MOV LR,PC; BX R6.
        self.code
            .extend([ALWAYS | 0x01A0_E00F, ALWAYS | 0x012F_FF16]);
    }

    /// A loop that counts in memory, around one that goes round a few times or many. At the
    /// ends of both, all registers are what they were a round ago.
    fn nested_loops(&mut self) {
        let rounds = 1 + self.random.below(60);
        let inner = 1 + self.random.below(3) * self.random.below(60);
        let counter = 0x8_0000 | COUNTER;
        self.code
            .extend([0xE3A0_0000, ALWAYS | 0x0580_0000 | counter]); // MOV R0,#0; STR
        let start = self.code.len();
        self.code.extend([
            ALWAYS | 0x0590_0000 | counter, // LDR R0,[R8,#n]
            0xE280_0001,                    // ADD R0,R0,#1
            ALWAYS | 0x0580_0000 | counter, // STR R0,[R8,#n]
            0xE3A0_0000,                    // MOV R0,#0
            0xE3A0_1000 | inner,            // MOV R1,#n
            0xE251_1001,                    // SUBS R1,R1,#1
        ]);
        self.code.push(0x1AFF_FFFD); // BNE to SUBS
        self.code.extend([
            ALWAYS | 0x0590_0000 | counter,
            0xE350_0000 | rounds, // CMP R0,#n
            0xE3A0_0000,          // MOV R0,#0
        ]);
        let back = (start as u32).wrapping_sub(self.code.len() as u32 + 2) & 0xFF_FFFF;
        self.code.push(0x1A00_0000 | back);
    }

    /// The same in Thumb, with an inner loop that ends in the middle.
    fn nested_loops_in_thumb(&mut self) {
        self.write(0x0300_1000 + COUNTER, 0);
        self.set(1, 0x0300_1000 + COUNTER);
        let rounds = 1 + self.random.below(60);
        self.code.extend([
            0xE3A0_2000 | rounds, // MOV R2,#n
            0xE3A0_3000,          // MOV R3,#0
            0xE28F_0001,          // ADD R0,PC,#1
            0xE12F_FF10,          // BX R0
            0x3001_6808,          // outer: LDR R0,[R1]; ADD R0,#1
            0x2000_6008,          // STR R0,[R1]; MOV R0,#0
            0x2400_4280,          // CMP R0,R0; MOV R4,#0
            0x406C_2501,          // MOV R5,#1; inner: EOR R4,R5
            0xE7FC_D000,          // BEQ behind the loop; B inner
            0x4293_680B,          // LDR R3,[R1]; CMP R3,R2
            0x2300_D002,          // BEQ to the end; MOV R3,#0
            0x46C0_E7F0,          // B outer
            0x46C0_4778,          // BX PC; NOP
        ]);
    }

    /// The routine that waits, with a store in its loop or without.
    fn wait_in_ram(&mut self) {
        let choice = [STORE, NOTHING][self.random.below(2) as usize];
        self.write(CHOICE, choice);
        self.call(WAITING);
    }

    /// Starts a tone that ends by itself, and waits for that.
    fn wait_for_silence(&mut self) {
        let length = 62 + self.random.below(2);
        for (place, value) in [(0x62, 0xF000 | length), (0x64, 0xC400)] {
            self.set(0, value);
            self.halfword(false, 0, 12, place);
        }
        self.halfword(true, 0, 12, 0x84);
        self.code.extend([0xE310_0001, 0x1AFF_FFFC]); // TST R0,#1; BNE to LDRH
    }

    /// Another start and speed for a timer, or only another way to count.
    fn change_timer(&mut self) {
        let timer = 0x0400_0100 + 4 * (1 + self.random.below(3));
        // Not so fast that the program never gets to do anything.
        let reload = self.random.below(0x1_0000) & 0xF7FF;
        let control = 0x80 | self.random.next() & 0xC7;
        if self.random.below(2) == 0 {
            self.write(timer, control << 16 | reload);
        } else {
            self.set(6, timer);
            self.set(7, control);
            self.halfword(false, 7, 6, 2);
        }
    }

    /// Starts a DMA channel, or changes one while it is on. Data lands where no code is.
    fn change_dma(&mut self) {
        let channel = 0x0400_00B0 + 12 * self.random.below(4);
        let mut control = 0x8000 | self.random.next() >> 8 & 0x77E0;
        if control & 0x240 == 0x200 {
            // Repeated without end it would walk through all memory: back to its start.
            control |= 0x60;
        }
        if self.random.below(4) == 0 {
            self.set(6, channel);
            self.set(7, control);
            self.halfword(false, 7, 6, 10);
            return;
        }
        if self.random.below(4) != 0 {
            self.write(channel + 8, 0);
        }
        let sources = [
            0x0200_4000,
            0x0300_4000,
            0x0600_4000,
            0x0800_0000,
            0x0C00_0800,
        ];
        let targets = [
            0x0200_8000,
            0x0203_FC00,
            0x0300_4000,
            0x0501_0000,
            0x0600_1000,
            0x0600_C000,
            0x0701_0000,
        ];
        let source = sources[self.random.below(5) as usize] + self.random.below(0x800);
        let kinds = if self.is_calm { 3 } else { 7 };
        let target = targets[self.random.below(kinds) as usize] + self.random.below(0x800);
        let count = 1 + self.random.below(0x180);
        self.write(channel, source);
        self.write(channel + 4, target);
        self.write(channel + 8, control << 16 | count);
    }

    /// Everything below 0x4400 calculates with R0 to R7; the rest is loads and stores on
    /// the stack, and short branches forward.
    fn thumb_opcode(&mut self) -> u32 {
        match self.random.below(8) {
            0..=4 => self.random.below(0x4400),
            5 => 0x9000 | self.random.below(0x1000),
            // CMP #n, often with a branch behind it.
            6 => 0x2800 | self.random.below(0x800),
            _ => 0xD000 | self.random.below(14) << 8 | self.random.below(3),
        }
    }

    /// Two Thumb opcodes that often stand together.
    fn thumb_pair(&mut self) -> u32 {
        let (a, b, c) = (self.low(), self.low(), self.low());
        if self.random.below(2) == 0 {
            // LSL A,B,#n; LSR or ASR C,A,#n.
            let first = self.random.below(32) << 6 | b << 3 | a;
            let second = (1 + self.random.below(2)) << 11 | self.random.below(32) << 6 | a << 3 | c;
            first | second << 16
        } else {
            // SUB, ADD or CMP A,#n; a branch over the next one.
            let first = (5 + self.random.below(3)) << 11 | a << 8 | self.random.below(256);
            first | (0xD000 | self.random.below(14) << 8) << 16
        }
    }

    fn routine_opcodes(&mut self) -> u32 {
        if self.random.below(2) == 0 {
            self.thumb_pair()
        } else {
            self.random.below(0x4400) | self.random.below(0x4400) << 16
        }
    }

    fn thumb(&mut self) {
        // ADD R0,PC,#1; BX R0.
        self.code
            .extend([ALWAYS | 0x028F_0001, ALWAYS | 0x012F_FF10]);
        for _ in 0..4 + self.random.below(12) {
            let pair = if self.random.below(2) == 0 {
                self.thumb_pair()
            } else {
                self.thumb_opcode() | self.thumb_opcode() << 16
            };
            self.code.push(pair);
        }
        // Room for branches to land in, then BX PC; NOP.
        self.code.extend([0x46C0_46C0, 0x46C0_46C0, 0x46C0_4778]);
    }

    fn calculation(&mut self) {
        let condition = if self.random.below(3) == 0 {
            self.random.below(14)
        } else {
            14
        };
        let (rd, rn, rm) = (self.low(), self.low(), self.low());
        let kind = self.random.below(16);
        let flags = u32::from(self.random.below(2) != 0 || (8..12).contains(&kind));
        let operand = match self.random.below(4) {
            0 | 1 => 1 << 25 | self.random.below(0x1000),
            2 => self.random.below(0x100) << 4 & 0xFE0 | rm,
            _ => self.low() << 8 | self.random.below(4) << 5 | 0x10 | rm,
        };
        self.code
            .push(condition << 28 | kind << 21 | flags << 20 | rn << 16 | rd << 12 | operand);
        if self.random.below(2) == 0 {
            // SUBS, ADDS or CMP with a number, and a branch over the next one or two.
            let kind = [0x25, 0x29, 0x35][self.random.below(3) as usize];
            let number = self.random.below(0x1000);
            self.code
                .push(ALWAYS | kind << 20 | rn << 16 | rd << 12 | number);
            let over = self.random.below(2);
            self.code
                .push(self.random.below(14) << 28 | 0x0A00_0000 | over);
            self.code.extend([0xE1A0_0000; 2]);
        }
    }

    fn step(&mut self) {
        match self.random.below(19) {
            0..=2 => self.calculation(),
            3 => self.thumb(),
            // LDR, STR, LDRB, STRB with [R8,#n].
            4 | 5 => {
                let kind = self.random.below(4) << 20 & 0x10_0000 | self.random.below(2) << 22;
                let place = self.random.below(0x400);
                let rd = self.low();
                self.code
                    .push(ALWAYS | 0x0588_0000 | kind | rd << 12 | place);
            }
            // STRH to video memory: [R9 to R11,#n].
            6 | 7 if self.is_calm => self.thumb(),
            6 | 7 => {
                let base = 9 + self.random.below(3);
                let (rd, place) = (self.low(), self.random.below(0x80) * 2);
                self.halfword(false, rd, base, place);
            }
            // Video registers: anything but the interrupts of DISPSTAT.
            8 => {
                let places = [
                    0, 8, 10, 12, 14, 16, 18, 20, 22, 32, 34, 40, 44, 64, 68, 72, 74,
                ];
                let more = [76, 80, 82, 84];
                let which = if self.is_calm {
                    19 + self.random.below(2)
                } else {
                    self.random.below(21)
                };
                let which = which as usize;
                let place = places.iter().chain(&more).nth(which).copied().unwrap_or(0);
                let rd = self.low();
                if place == 0 {
                    let control = self.control();
                    self.set(rd, control);
                }
                self.halfword(false, rd, 12, place);
            }
            // Wait for a line: LDRH R0,[R12,#6]; TST R0,#n; BNE.
            9 => {
                let lines = 1 << self.random.below(6);
                self.code.extend([
                    ALWAYS | 0x01DC_00B6,
                    ALWAYS | 0x0310_0000 | lines,
                    0x1AFF_FFFC,
                ]);
            }
            // A delay: MOV R1,#n; SUBS R1,#1; BNE.
            10 => {
                let rounds = 1 + self.random.below(255);
                self.code.extend([
                    ALWAYS | 0x03A0_1000 | rounds,
                    ALWAYS | 0x0251_1001,
                    0x1AFF_FFFD,
                ]);
            }
            11 => self.changed_routine(),
            12 if self.random.below(2) == 0 => self.nested_loops(),
            12 => self.nested_loops_in_thumb(),
            13 => self.wait_in_ram(),
            14 => self.wait_for_silence(),
            15 => self.change_timer(),
            16 | 17 => self.change_dma(),
            // A sound register, or four samples: STRH or STR with an address of its own.
            _ => {
                let place = 0x60 + 2 * self.random.below(0x24);
                let (rd, samples) = (self.low() | 1, self.random.below(2) * 4);
                let is_register = self.random.below(2) == 0 && !(0x80..0x90).contains(&place);
                self.set(
                    6,
                    0x0400_0000 + if is_register { place } else { 0xA0 + samples },
                );
                self.code.push(if is_register {
                    ALWAYS | 0x01C6_00B0 | rd << 12
                } else {
                    ALWAYS | 0x0586_0000 | rd << 12
                });
            }
        }
    }

    /// Writes one or two opcodes of a routine, then calls it.
    fn changed_routine(&mut self) {
        let routine = ROUTINES[self.random.below(2) as usize];
        let place = routine + 2 * self.random.below(ROUTINE_LENGTH - 1);
        let opcodes = self.routine_opcodes();
        self.set(6, place);
        self.set(7, opcodes);
        if place & 2 == 0 && self.random.below(2) == 0 {
            self.code.push(ALWAYS | 0x0586_7000); // STR R7,[R6]
        } else {
            self.code.push(ALWAYS | 0x01C6_70B0); // STRH R7,[R6]
        }
        self.call(routine | 1);
    }
}

/// Runs such a program with something to see in video memory.
pub fn noisy_console(mark: &[u8], seed: u32) -> Console {
    let mut random = Random(seed * 77 + 5);
    let mut console = console(mark, &random_program(&mut random, seed.is_multiple_of(4)));
    for byte in &mut console.memory[VRAM..ROM] {
        // Half of it empty, so that something shows behind the front.
        *byte = random.next() as u8 * random.below(2) as u8;
    }
    console.refresh_video();
    console
}

/// A program that does random things for ever, with interrupts at every VBlank and mostly HBlank.
fn random_program(random: &mut Random, is_calm: bool) -> Vec<u32> {
    // At the front: the interrupt handler. LDRH R1,[R0,#0x202] by way of R0 = 0x4000200;
    // acknowledge; count in RAM; the count becomes a scroll offset; BX LR.
    let handler = [
        ALWAYS | 0x03A0_0301, // MOV R0,#0x4000000
        ALWAYS | 0x0280_3C02, // ADD R3,R0,#0x200
        ALWAYS | 0x01D3_10B2, // LDRH R1,[R3,#2]
        ALWAYS | 0x01C3_10B2, // STRH R1,[R3,#2]
        ALWAYS | 0x03A0_2403, // MOV R2,#0x3000000
        ALWAYS | 0x0592_1000, // LDR R1,[R2]
        ALWAYS | 0x0281_1001, // ADD R1,R1,#1
        ALWAYS | 0x0582_1000, // STR R1,[R2]
        // STRH R1,[R0,#0x10], or without scrolling NOP.
        if is_calm {
            0xE1A0_0000
        } else {
            ALWAYS | 0x01C0_11B0
        },
        ALWAYS | 0x012F_FF1E, // BX LR
    ];
    let mut writer = Writer {
        random,
        is_calm,
        code: vec![ALWAYS | 0x0A00_0000 | (handler.len() as u32 - 1)],
    };
    writer.code.extend(handler);
    writer.set(13, 0x0300_0400);
    writer.set(0, 0x0300_7FFC);
    writer.set(1, ORIGIN + 4);
    writer.code.push(ALWAYS | 0x0580_1000);
    for routine in ROUTINES {
        for place in 0..ROUTINE_LENGTH / 2 {
            let opcodes = writer.routine_opcodes();
            writer.write(routine + 4 * place, opcodes);
        }
        writer.write(routine + 2 * ROUTINE_LENGTH, 0x4770_4770); // BX LR
    }
    let waiting = [
        0xE598_7600, // LDR R7,[R8,#0x600]
        0xE287_7001, // ADD R7,R7,#1
        NOTHING,     // or STORE
        0xE3A0_7000, // MOV R7,#0
        0xE1DC_00B6, // LDRH R0,[R12,#6]
        0xE310_0004, // TST R0,#4
        0xE3A0_0000, // MOV R0,#0
        0x1AFF_FFF7, // BNE to the start
        0xE12F_FF1E, // BX LR
    ];
    for (address, opcode) in (WAITING..).step_by(4).zip(waiting) {
        writer.write(address, opcode);
    }
    // DISPSTAT, IE, IME, and a fast cartridge or a slow one.
    writer.set(12, 0x0400_0000);
    let waits = if writer.random.below(2) == 0 {
        0x4317
    } else {
        0
    };
    let control = writer.control();
    let effects = writer.random.below(0x4000);
    // The sample channels play by timer 0 or 1, and timers and DMA may interrupt.
    let mixer = 0x330E | writer.random.next() & 0x4400;
    let interrupts = [3, 0xF7B][writer.random.below(2) as usize];
    let at_hblank = u32::from(writer.random.below(4) != 0) << 4;
    for (address, value) in [
        (0x0400_0000, control),
        (0x0400_0004, 8 | at_hblank),
        (0x0400_0050, effects),
        // All sound channels, and a timer that drives the samples.
        (0x0400_0084, 0x80),
        (0x0400_0080, 0xFF77),
        (0x0400_0082, mixer),
        (0x0400_0100, 0x0080_FE00),
        // Zero units would be the most of all.
        (0x0400_00B8, 0x40),
        (0x0400_00C4, 0x40),
        (0x0400_00D0, 0x40),
        (0x0400_00DC, 0x40),
        (0x0400_0200, interrupts),
        (0x0400_0204, waits),
        (0x0400_0208, 1),
    ] {
        writer.set(0, address);
        writer.set(1, value);
        // STRH, but STR for the timer's two halves.
        writer.code.push(if value >> 16 == 0 {
            ALWAYS | 0x01C0_10B0
        } else {
            ALWAYS | 0x0580_1000
        });
    }
    let start = writer.address();
    writer.set(8, 0x0300_1000);
    for step in 0..120 {
        if step % 20 == 0 {
            for (register, base, size) in [
                (9, 0x0600_0000, 0x1_7E00),
                (10, 0x0500_0000, 0x300),
                (11, 0x0700_0000, 0x300),
            ] {
                let start = base + (writer.random.below(size) & !1);
                writer.set(register, start);
            }
            for register in 0..8 {
                let value = writer.random.next();
                writer.set(register, value);
            }
        }
        writer.step();
    }
    let back = start.wrapping_sub(writer.address() + 8) >> 2 & 0xFF_FFFF;
    writer.code.push(ALWAYS | 0x0A00_0000 | back);
    writer.code
}
