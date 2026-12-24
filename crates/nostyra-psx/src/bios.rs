//! Our own replacement for the console's BIOS.
//!
//! Written from the documentation of what the original does; not one byte of it is in here.
//! The functions are Rust, but everything they remember lies in the console's own memory,
//! at the documented places where programs look for it. So programs can patch it as usual,
//! and a save state holds it without further ado.
//!
//! The jump tables point to stubs, each one an opcode that no real processor knows. Where a
//! function has to call back into the program, it leaves the address of another stub as the
//! return address and keeps what it needs in saved registers or on the stack, like compiled
//! code would.

use crate::console::Console;
use crate::cpu::{cop0, status};
use crate::memory::{Byte, Half, Size, Word, RAM, ROM, SCRATCHPAD};

/// Register numbers.
pub mod reg {
    pub const V0: usize = 2;
    pub const V1: usize = 3;
    pub const A0: usize = 4;
    pub const T1: usize = 9;
    pub const S0: usize = 16;
    pub const GP: usize = 28;
    pub const SP: usize = 29;
    pub const FP: usize = 30;
    pub const RA: usize = 31;
}

/// Where things are in the first 64 KiB of RAM.
pub mod place {
    pub const RAM_MEGABYTES: u32 = 0x60;
    pub const EXCEPTION_VECTOR: u32 = 0x80;
    /// Table of tables: address and size of the control blocks.
    pub const CHAINS: u32 = 0x100;
    pub const PROCESS: u32 = 0x108;
    pub const THREADS: u32 = 0x110;
    pub const EVENTS: u32 = 0x120;
    pub const FILES: u32 = 0x140;
    pub const DEVICES: u32 = 0x150;
    pub const A_TABLE: u32 = 0x200;
    pub const DISPATCHERS: u32 = 0x500;
    /// Continuations of functions that call back into the program.
    pub const STUBS: u32 = 0x600;
    pub const B_TABLE: u32 = 0xA00;
    pub const C_TABLE: u32 = 0xB80;
    pub const EXCEPTION_HANDLER: u32 = 0xC80;
    pub const FUNCTIONS: u32 = 0x1000;
    /// GetConf, whose first two opcodes programs take apart.
    pub const GET_CONF: u32 = 0x1500;
    /// The handler that programs replace to wait for the memory card.
    pub const CARD_HANDLER: u32 = 0x1600;
    /// ChangeClearPad and what programs expect behind it.
    pub const PAD_FUNCTIONS: u32 = 0x2000;

    pub const VARIABLES: u32 = 0x7400;
    /// Numbers of events and threads, and the top of the stack, for the boot file.
    pub const CONFIGURATION: u32 = VARIABLES;
    /// The registers that a finished exception handler goes on with: pointer.
    pub const EXIT: u32 = VARIABLES + 0x0C;
    pub const RANDOM: u32 = VARIABLES + 0x10;
    /// First and last address of the two heaps.
    pub const USER_HEAP: u32 = VARIABLES + 0x14;
    pub const KERNEL_HEAP: u32 = VARIABLES + 0x1C;
    /// Whether the handlers of the timers and the picture acknowledge their interrupts.
    pub const TIMER_CLEARS: u32 = VARIABLES + 0x24;
    pub const AUTO_CLEARS: u32 = VARIABLES + 0x34;
    pub const TOKEN: u32 = VARIABLES + 0x64;
    pub const DEFAULT_EXIT: u32 = VARIABLES + 0x70;
    pub const KERNEL_NAME: u32 = VARIABLES + 0x380;
    /// Elements of the handler chains.
    pub const ELEMENTS: u32 = VARIABLES + 0xA0;
    pub const TOKEN_BUFFER: u32 = VARIABLES + 0x200;
    /// Element of the handler chains for controllers and cards.
    pub const PORT_ELEMENT: u32 = VARIABLES + 0x400;
    pub const PAD_BUFFERS: u32 = VARIABLES + 0x410;
    /// What is sent to the controllers: address and an unused word, twice.
    pub const PAD_OUTPUT: u32 = VARIABLES + 0x420;
    pub const PADS_ENABLED: u32 = VARIABLES + 0x430;
    /// Whether the handler acknowledges the picture's interrupt.
    pub const PAD_CLEARS: u32 = VARIABLES + 0x434;
    pub const PAD_TARGET: u32 = VARIABLES + 0x438;
    pub const CARD_STATUS: u32 = VARIABLES + 0x440;
    pub const CARD_CHANNEL: u32 = VARIABLES + 0x448;
    pub const CARD_IGNORES_NEW: u32 = VARIABLES + 0x44C;
    pub const CARD_REQUEST: u32 = VARIABLES + 0x450;
    /// The handler for controllers and cards is in its chain.
    pub const PORTS_STARTED: u32 = VARIABLES + 0x43C;
    /// A function for files has had its look at the card.
    pub const CARD_VISITED: u32 = VARIABLES + 0x46C;
    pub const CARD_FIND_MODE: u32 = VARIABLES + 0x460;
    pub const FILE_ERROR: u32 = VARIABLES + 0x464;
    pub const FILE_BYTE: u32 = VARIABLES + 0x468;
    /// Next block, port and pattern of a search on a card.
    pub const SEARCH: u32 = VARIABLES + 0x470;
    pub const OWN_PAD_BUFFERS: u32 = VARIABLES + 0x4A0;
    /// Current directory of the disc.
    pub const DIRECTORY: u32 = VARIABLES + 0x500;
    pub const PROGRAM_HEADER: u32 = VARIABLES + 0x600;
    pub const DEVICE_NAMES: u32 = VARIABLES + 0x640;
    pub const FILE_BLOCKS: u32 = VARIABLES + 0x700;
    pub const DEVICE_BLOCKS: u32 = VARIABLES + 0xA00;
    /// What stands behind the program's name in SYSTEM.CNF.
    pub const PROGRAM_ARGUMENTS: u32 = 0x180;
    pub const EXCEPTION_STACK: u32 = 0xC000;
    pub const KERNEL_MEMORY: u32 = 0xE000;
    pub const KERNEL_MEMORY_SIZE: u32 = 0x2000;
}

pub const A: u32 = 0;
pub const B: u32 = 0x100;
pub const C: u32 = 0x200;
/// Numbers of the stubs behind [`place::STUBS`].
pub mod stub {
    pub const FIRST: u32 = 0x300;
    pub const EXCEPTION: u32 = 0x300;
    pub const AFTER_CHECK: u32 = 0x301;
    pub const AFTER_HANDLER: u32 = 0x302;
    pub const AFTER_EVENT: u32 = 0x303;
    pub const SYSCALL: u32 = 0x304;
    pub const DEFAULT_HANDLER: u32 = 0x305;
    pub const DEFAULT_NEXT: u32 = 0x306;
    pub const RETURN_FROM_EXCEPTION: u32 = 0x307;
    pub const UNRESOLVED: u32 = 0x308;
    /// Four each: timers 0 to 2, and the picture.
    /// A program came back that nobody waits for.
    pub const LOST: u32 = 0x309;
    pub const PROGRAM_DONE: u32 = 0x30A;
    pub const PORT_CHECK: u32 = 0x30B;
    pub const PORT_HANDLER: u32 = 0x30C;
    pub const PORT_NEXT: u32 = 0x30D;
    pub const AFTER_COMPARE: u32 = 0x30E;
    /// Functions that programs find by their distance from ChangeClearPad.
    pub const SET_PAD_OUTPUT: u32 = 0x320;
    pub const ENABLE_PADS: u32 = 0x321;
    pub const DISABLE_PADS: u32 = 0x322;
    pub const TIMER_CHECK: u32 = 0x310;
    pub const TIMER_HANDLER: u32 = 0x314;
    pub const TIMER_DONE: u32 = 0x318;
    pub const LAST: u32 = 0x3FF;
}

/// What it takes to print a character.
pub const PRINT_TIME: u64 = 100;

/// The opcode of a call into the BIOS.
const TRAP: u32 = 0x3F << 26;

/// Few opcodes, for the parts that have to be real code.
mod assemble {
    pub fn lui(t: u32, value: u32) -> u32 {
        0x3C00_0000 | t << 16 | value & 0xFFFF
    }
    pub fn addiu(t: u32, s: u32, value: u32) -> u32 {
        0x2400_0000 | s << 21 | t << 16 | value & 0xFFFF
    }
    pub fn load(t: u32, s: u32, offset: u32) -> u32 {
        0x8C00_0000 | s << 21 | t << 16 | offset & 0xFFFF
    }
    pub fn store(t: u32, s: u32, offset: u32) -> u32 {
        0xAC00_0000 | s << 21 | t << 16 | offset & 0xFFFF
    }
    pub fn jump(s: u32) -> u32 {
        8 | s << 21
    }
    pub fn shift_left(d: u32, t: u32, by: u32) -> u32 {
        t << 16 | d << 11 | by << 6
    }
    pub fn from_cop0(t: u32, d: u32) -> u32 {
        0x4000_0000 | t << 16 | d << 11
    }
}

/// The address of a continuation.
pub fn stub_address(number: u32) -> u32 {
    place::STUBS + (number - stub::FIRST) * 4
}

impl Console {
    /// Lays out the BIOS in memory, as the original leaves it when it starts a program.
    pub(crate) fn start_bios(&mut self) {
        use assemble::*;
        let at = place::A_TABLE;
        for n in 0..0xC0 {
            self.poke32(at + 4 * n, place::FUNCTIONS + 4 * n);
            self.poke32(place::FUNCTIONS + 4 * n, TRAP | A | n);
        }
        for (table, first, count, offset) in [
            (place::B_TABLE, B, 0x60, 0xC0),
            (place::C_TABLE, C, 0x20, 0x120),
        ] {
            for n in 0..count {
                let function = place::FUNCTIONS + 4 * (offset + n);
                self.poke32(table + 4 * n, function);
                self.poke32(function, TRAP | first | n);
            }
        }
        for number in stub::FIRST..=stub::LAST {
            self.poke32(stub_address(number), TRAP | number);
        }

        // The three vectors: through a table, with the number in register 9.
        for (i, table) in [place::A_TABLE, place::B_TABLE, place::C_TABLE]
            .into_iter()
            .enumerate()
        {
            let i = i as u32;
            let dispatcher = place::DISPATCHERS + 0x20 * i;
            let code = [addiu(10, 0, dispatcher), jump(10), 0, 0];
            self.poke_words(0xA0 + 0x10 * i, &code);
            let code = [shift_left(10, 9, 2), load(10, 10, table), 0, jump(10), 0];
            self.poke_words(dispatcher, &code);
        }
        let vector = [
            lui(26, 0),
            addiu(26, 26, place::EXCEPTION_HANDLER),
            jump(26),
            0,
        ];
        self.poke_words(place::EXCEPTION_VECTOR, &vector);
        // Programs that follow null pointers depend on what is there.
        self.poke_words(0, &vector);
        self.poke32(0, 3);

        // The start of the handler is real code, because many programs write over it.
        let handler = place::EXCEPTION_HANDLER;
        let code = [
            0,
            0,
            addiu(26, 0, 0x100),
            load(26, 26, 8),
            0,
            load(26, 26, 0),
            0,
            0x2000_0000 | 26 << 21 | 26 << 16 | 8,
            0,
            0,
            store(1, 26, 4),
            store(2, 26, 8),
            from_cop0(2, 13),
            store(3, 26, 0xC),
            from_cop0(3, 14),
            store(31, 26, 0x7C),
        ];
        self.poke_words(handler, &code);
        self.poke_words(
            handler + 0x70,
            &[
                lui(2, place::CARD_HANDLER >> 16),
                addiu(2, 2, place::CARD_HANDLER),
            ],
        );
        self.poke32(handler + 0x90, TRAP | stub::EXCEPTION);
        self.poke32(place::C_TABLE + 4 * 6, handler);

        let conf = place::CONFIGURATION;
        self.poke_words(
            place::GET_CONF,
            &[lui(2, 0), load(2, 2, conf + 8), TRAP | A | 0x9D],
        );
        self.poke32(place::A_TABLE + 4 * 0x9D, place::GET_CONF);

        let pad = place::PAD_FUNCTIONS;
        self.poke32(place::B_TABLE + 4 * 0x5B, pad);
        for (offset, number) in [
            (0, B | 0x5B),
            (0x7A0, stub::SET_PAD_OUTPUT),
            (0x884, stub::ENABLE_PADS),
            (0x894, stub::DISABLE_PADS),
        ] {
            self.poke32(pad + offset, TRAP | number);
        }
        self.install_devices();
        self.poke_bytes(place::KERNEL_NAME, b"Nostyra built-in BIOS\0");

        self.poke32(place::RAM_MEGABYTES, 2);
        self.poke32(place::RAM_MEGABYTES + 8, 0xFF);
        self.poke_words(
            place::DEFAULT_EXIT,
            &[
                stub_address(stub::RETURN_FROM_EXCEPTION),
                place::EXCEPTION_STACK - 4,
            ],
        );
        self.poke32(place::EXIT, place::DEFAULT_EXIT);
        for i in 0..4 {
            self.poke32(place::TIMER_CLEARS + 4 * i, 1);
        }
        self.configure(0x10, 4, 0x801F_FF00);

        self.code.cache_control = 0x1E988;
        self.control = [
            0x1F00_0000,
            0x1F80_2000,
            0x0013_243F,
            0x0000_3022,
            0x0013_243F,
            0x2009_31E1,
            0x0002_0843,
            0x0007_0777,
            0x0003_1125,
            0x0000_0B88,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        self.cpu.cop0[cop0::STATUS] = 0x4000_0000 | 0x401;
        self.schedule();
    }

    /// Puts an executable file in memory and makes it the next thing to run.
    pub fn start_program(&mut self, file: &[u8]) -> bool {
        let word = |at: usize| {
            file.get(at..at + 4)
                .and_then(|bytes| bytes.try_into().ok())
                .map_or(0, u32::from_le_bytes)
        };
        if file.len() < 0x800 || !file.starts_with(b"PS-X EXE") {
            return false;
        }
        self.place_program(file);
        self.cpu.r[reg::GP] = word(0x14);
        let stack = match word(0x30) {
            0 => 0x801F_FF00,
            stack => stack.wrapping_add(word(0x34)),
        };
        self.cpu.r[reg::SP] = stack;
        self.cpu.r[reg::FP] = stack;
        self.cpu.r[reg::A0] = 1;
        self.cpu.r[reg::A0 + 1] = 0;
        self.cpu.pc = word(0x10);
        true
    }

    /// Copies the content of an executable file to where it belongs.
    pub(crate) fn place_program(&mut self, file: &[u8]) {
        let word =
            |at: usize| u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
        let (target, size) = (word(0x18), word(0x1C) as usize);
        let content = &file[0x800..];
        self.poke_bytes(target, &content[..size.min(RAM).min(content.len())]);
    }

    /// Lets interrupts in from here on.
    pub(crate) fn allow_interrupts(&mut self) {
        self.cpu.cop0[cop0::STATUS] |= 0x401;
    }

    /// An opcode of the BIOS was reached at `pc`. Every function sets the next address.
    pub(crate) fn bios_call(&mut self, number: u32, pc: u32) {
        // The function's own way in and out.
        self.clock += 30;
        self.cpu.pc = self.cpu.r[reg::RA];
        match number & 0xF00 {
            A => self.a_function(number & 0xFF, pc),
            B => self.b_function(number & 0xFF, pc),
            C => self.c_function(number & 0xFF, pc),
            _ => self.continue_function(number, pc),
        }
        self.schedule();
    }

    fn a_function(&mut self, number: u32, pc: u32) {
        match number {
            // The same functions are in both tables.
            0x00..=0x05 | 0x07..=0x09 => self.b_function(number + 0x32, pc),
            0x06 => self.halt(pc),
            0x41..=0x43 | 0x51 | 0x78 | 0x7C | 0x7E | 0x81 | 0xA4..=0xA6 => {
                self.disc_function(number, pc);
            }
            0xAB | 0xAC | 0xAF => self.card_function(number),
            0x3B..=0x3E => self.b_function(number + 1, pc),
            0x33 => self.heap_call(place::USER_HEAP, self.arg(0)),
            0x34 => self.release(self.arg(0)),
            0x37 => {
                let size = self.arg(0).wrapping_mul(self.arg(1));
                let block = self.allocate(place::USER_HEAP, size);
                if block != 0 {
                    self.fill(block, 0, size);
                }
                self.give(block);
            }
            0x38 => self.reallocate(),
            0x39 => {
                let (start, size) = (self.arg(0), self.arg(1));
                self.start_heap(place::USER_HEAP, start, size);
            }
            0x3A | 0x40 | 0xA1 => self.halt(pc),
            0x3F => self.print_formatted(),
            0x44 => {
                self.code.tags.fill(u32::MAX);
                self.clock += 3000;
            }
            0x45 => {}
            0x48 => self.poke_io(0x1F80_1814, self.arg(0)),
            0x49 => {
                self.poke_io(0x1F80_1810, self.arg(0));
                self.give(0);
            }
            0x4A => {
                let (start, source, count) = (self.clock, self.arg(0), self.arg(1));
                for i in 0..count {
                    if self.clock - start > 0x8000 {
                        // The rest after a look at the interrupts.
                        self.cpu.r[reg::A0] = source.wrapping_add(4 * i);
                        self.cpu.r[reg::A0 + 1] = count - i;
                        self.cpu.pc = pc;
                        return;
                    }
                    let word = self.peek32(source.wrapping_add(4 * i));
                    self.poke_io(0x1F80_1810, word);
                    self.clock += 10;
                }
                self.give(0);
            }
            0x46 | 0x47 => {
                let [x, y, width, height] = [0, 1, 2, 3].map(|i| self.arg(i) & 0xFFFF);
                for word in [0xA000_0000, y << 16 | x, height << 16 | width] {
                    self.poke_io(0x1F80_1810, word);
                }
                let source = self.arg(4);
                let count = (width * height).div_ceil(2).min(0x4_0000);
                for i in 0..count {
                    let word = self.peek32(source.wrapping_add(4 * i));
                    self.poke_io(0x1F80_1810, word);
                }
                self.clock += u64::from(count) * 2;
                self.give(0);
            }
            0x4B => {
                self.poke_io(0x1F80_1814, 0x0400_0002);
                let enabled = self.peek_io(0x1F80_10F0);
                self.poke_io(0x1F80_10F0, enabled | 0x800);
                self.poke_io(0x1F80_10A0, self.arg(0));
                self.poke_io(0x1F80_10A4, 0);
                self.poke_io(0x1F80_10A8, 0x0100_0401);
                self.give(0);
            }
            0x4C => {
                self.poke_io(0x1F80_10A8, 0x401);
                self.poke_io(0x1F80_1814, 0x0400_0000);
                self.poke_io(0x1F80_1814, 0x0200_0000);
                self.poke_io(0x1F80_1814, 0x0100_0000);
            }
            0x4E => {
                let is_busy = self.peek_io(0x1F80_10A8) & 1 << 24 != 0
                    || self.peek_io(0x1F80_1814) & 1 << 28 == 0;
                if is_busy {
                    return self.wait_at(pc);
                }
                self.give(0);
            }
            0x4D => {
                let status = self.peek_io(0x1F80_1814);
                self.give(status);
            }
            0x9C => {
                let (events, threads, stack) = (self.arg(0), self.arg(1), self.arg(2));
                self.configure(events, threads, stack);
            }
            0x9D => {
                for i in 0..3 {
                    let value = self.peek32(place::CONFIGURATION + 4 * i as u32);
                    self.poke32(self.arg(i), value);
                }
            }
            0x9F => self.poke32(place::RAM_MEGABYTES, self.arg(0)),
            0xB4 => {
                let value = match self.arg(0) {
                    0 => 0x1995_1204,
                    1 => 3,
                    2 => place::KERNEL_NAME,
                    5 => self.peek32(place::RAM_MEGABYTES) << 10,
                    7 => 0x400,
                    9 => 0x200,
                    12..=14 => 1,
                    _ => 0,
                };
                self.give(value);
            }
            0x4F | 0x50 | 0x52 | 0x53 | 0x9A | 0x9B => self.halt(pc),
            0xB5.. => self.cpu.pc = 0,
            0x31 => {
                let array = [self.arg(0), self.arg(1), self.arg(2)];
                self.sort(array, self.arg(3));
            }
            0x35 | 0x36 => self.search(number == 0x36),
            0x0A..=0x30 | 0x32 => self.text_function(number),
            // They do nothing, or nothing that a program could tell.
            0x54..=0x5B
            | 0x70..=0x93
            | 0x96..=0x99
            | 0xA2
            | 0xA3
            | 0xA7..=0xAA
            | 0xAE
            | 0xB0
            | 0xB1
            | 0xB3 => self.give(0),
            _ => self.miss('A', number),
        }
    }

    fn b_function(&mut self, number: u32, pc: u32) {
        match number {
            0x00 => self.heap_call(place::KERNEL_HEAP, self.arg(0)),
            0x01 => self.release(self.arg(0)),
            0x02..=0x06 => self.timer_function(number),
            0x07..=0x0D | 0x20 => self.event_function(number, pc),
            0x0E..=0x10 => self.thread_function(number),
            0x17 => self.return_from_exception(),
            0x18 => {
                self.poke32(place::EXIT, place::DEFAULT_EXIT);
                self.give(place::DEFAULT_EXIT);
            }
            0x19 => self.poke32(place::EXIT, self.arg(0)),
            0x12..=0x16 | 0x4A..=0x50 | 0x58 | 0x5B..=0x5D => self.port_function(number, pc),
            0x32..=0x37 | 0x3A | 0x3B | 0x40..=0x46 | 0x54 | 0x55 | 0x59 => {
                self.file_function(number, pc);
            }
            0x38 => self.halt(pc),
            0x39 => self.give(u32::from(self.arg(0) < 2)),
            0x3D => {
                self.print_byte(self.arg(0) as u8);
                self.give(self.arg(0));
            }
            0x3F => {
                let mut text = self.arg(0);
                if text == 0 {
                    b"<NULL>".iter().for_each(|&byte| self.print_byte(byte));
                    return;
                }
                while let byte @ 1.. = self.peek8(text) {
                    self.print_byte(byte);
                    self.clock += PRINT_TIME;
                    text = text.wrapping_add(1);
                }
            }
            // There is no font; its place is empty.
            0x51 => {
                self.miss('B', number);
                self.give(0xBFC6_6000);
            }
            0x56 => self.give(place::C_TABLE),
            0x57 => self.give(place::B_TABLE),
            0x1A..=0x1F | 0x21..=0x23 | 0x2A | 0x2B | 0x52 | 0x5A => self.halt(pc),
            0x11 | 0x24..=0x29 | 0x2C..=0x31 | 0x5E.. => self.cpu.pc = 0,
            // Nobody types.
            0x3C | 0x3E => self.give(0),
            _ => self.miss('B', number),
        }
    }

    fn c_function(&mut self, number: u32, pc: u32) {
        match number {
            // What SetConf does, for programs that do it themselves.
            0x00 => self.install_timer_handlers(self.arg(0)),
            0x01 => self.install_syscall_handler(self.arg(0)),
            0x04 => self.find_free_slot(place::EVENTS),
            0x05 => self.find_free_slot(place::THREADS),
            0x08 => self.start_heap(place::KERNEL_HEAP, self.arg(0), self.arg(1)),
            0x0C => self.install_default_handler(self.arg(0)),
            0x02 => self.enqueue_handler(self.arg(0), self.arg(1)),
            0x03 => self.dequeue_handler(self.arg(0), self.arg(1)),
            0x0A => {
                let at = place::TIMER_CLEARS + 4 * (self.arg(0) & 3);
                let old = self.peek32(at);
                self.poke32(at, self.arg(1));
                self.give(old);
            }
            0x0B => self.halt(pc),
            0x0D => {
                let irq = self.arg(0);
                if irq < 11 {
                    self.poke32(place::AUTO_CLEARS + 4 * irq, self.arg(1));
                }
            }
            0x1A => self.poke32(place::CARD_FIND_MODE, self.arg(0)),
            0x1D => self.give(self.peek32(place::CARD_FIND_MODE)),
            0x1E.. => self.cpu.pc = 0,
            _ => self.miss('C', number),
        }
    }

    /// A function that is not there. Whoever looks at what programs print will see it.
    fn miss(&mut self, table: char, number: u32) {
        if let Some(printed) = &mut self.printed {
            printed.extend(format!("\nmissing call: {table}({number:02X})\n").bytes());
        }
        self.give(0);
    }

    /// The program is over, or lost: nothing but interrupts from here on.
    pub(crate) fn halt(&mut self, pc: u32) {
        self.wait_at(pc);
    }

    /// Runs the call at `pc` once more after the next event.
    pub(crate) fn wait_at(&mut self, pc: u32) {
        self.cpu.pc = pc;
        self.clock = self.next_event.clamp(self.clock, self.clock + 2000);
    }

    /// A parameter; the fifth one and later ones are on the stack.
    pub(crate) fn arg(&self, i: usize) -> u32 {
        if i < 4 {
            self.cpu.r[reg::A0 + i]
        } else {
            self.peek32(self.cpu.r[reg::SP].wrapping_add(4 * i as u32))
        }
    }

    /// Sets the return value.
    pub(crate) fn give(&mut self, value: u32) {
        self.cpu.r[reg::V0] = value;
    }

    /// Calls a function of the program, which returns to a stub.
    pub(crate) fn call(&mut self, function: u32, back: u32) {
        self.cpu.pc = function;
        self.cpu.r[reg::RA] = stub_address(back);
    }

    fn peek<S: Size>(&self, address: u32) -> u32 {
        let physical = address as usize & 0x1FFF_FFFF;
        match physical {
            0..=0x7F_FFFF => S::read(&self.memory.ram[..], physical & (RAM - S::BYTES as usize)),
            0x1F80_0000..=0x1F80_03FF => S::read(
                &self.memory.scratchpad,
                physical & (SCRATCHPAD - S::BYTES as usize),
            ),
            0x1FC0_0000..=0x1FC7_FFFF => {
                S::read(&self.memory.rom[..], physical & (ROM - S::BYTES as usize))
            }
            _ => 0,
        }
    }

    fn poke<S: Size>(&mut self, address: u32, value: u32) {
        let physical = address as usize & 0x1FFF_FFFF;
        match physical {
            0..=0x7F_FFFF => {
                let at = physical & (RAM - S::BYTES as usize);
                S::write(&mut self.memory.ram[..], at, value);
                self.code.written(at);
            }
            0x1F80_0000..=0x1F80_03FF => {
                let at = physical & (SCRATCHPAD - S::BYTES as usize);
                S::write(&mut self.memory.scratchpad, at, value);
            }
            _ => {}
        }
    }

    pub(crate) fn peek32(&self, address: u32) -> u32 {
        self.peek::<Word>(address)
    }

    /// A field of a block whose address may be anything.
    pub(crate) fn peek_in(&self, block: u32, offset: u32) -> u32 {
        self.peek32(block.wrapping_add(offset))
    }

    pub(crate) fn poke_in(&mut self, block: u32, offset: u32, value: u32) {
        self.poke32(block.wrapping_add(offset), value);
    }

    pub(crate) fn peek16(&self, address: u32) -> u16 {
        self.peek::<Half>(address) as u16
    }

    pub(crate) fn peek8(&self, address: u32) -> u8 {
        self.peek::<Byte>(address) as u8
    }

    pub(crate) fn poke32(&mut self, address: u32, value: u32) {
        self.poke::<Word>(address, value);
    }

    pub(crate) fn poke16(&mut self, address: u32, value: u16) {
        self.poke::<Half>(address, value.into());
    }

    pub(crate) fn poke8(&mut self, address: u32, value: u8) {
        self.poke::<Byte>(address, value.into());
    }

    fn poke_words(&mut self, address: u32, words: &[u32]) {
        for (i, &word) in words.iter().enumerate() {
            self.poke32(address + 4 * i as u32, word);
        }
    }

    pub(crate) fn fill(&mut self, address: u32, byte: u8, length: u32) {
        let length = length.min(RAM as u32);
        for i in 0..length {
            self.poke8(address.wrapping_add(i), byte);
        }
        self.clock += u64::from(length);
    }

    pub(crate) fn peek_io(&mut self, address: u32) -> u32 {
        self.catch_up(self.clock);
        self.read_io(address, 4, self.clock)
    }

    pub(crate) fn poke_io(&mut self, address: u32, value: u32) {
        self.catch_up(self.clock);
        self.write_io(address, value, 4, self.clock);
    }

    /// Whether the program runs with interrupts on.
    pub(crate) fn lets_interrupts_in(&self) -> bool {
        self.cpu.status() & (status::INTERRUPTS | 0x400) == status::INTERRUPTS | 0x400
    }
}
