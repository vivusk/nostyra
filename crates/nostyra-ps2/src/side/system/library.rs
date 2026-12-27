//! The libraries that built-in modules offer, by their names, and their functions by
//! number. Libraries of modules that run for real are entered when these tell of them.

use super::{error, Side};
use crate::side::cpu::{A0, GP};
use crate::side::dma;

const EXPORTS: u32 = 0x41C0_0000;

/// A library out of a module: its name, version and functions.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Library {
    pub at: u32,
    pub name: String,
    pub version: u16,
    pub functions: Vec<u32>,
}

kept!(Library {
    at,
    name,
    version,
    functions
});

/// Those of the system itself. The place in this list, plus one, is what a call has.
pub const KERNEL: [&str; 22] = [
    "sysmem", "loadcore", "intrman", "dmacman", "timrman", "sysclib", "heaplib", "thbase",
    "thevent", "thsemap", "thmsgbx", "thfpool", "thvpool", "vblank", "ioman", "modload", "stdio",
    "sifman", "sifcmd", "cdvdman", "secrman", "excepman",
];

pub fn number_of(name: &str) -> Option<u32> {
    let place = KERNEL.iter().position(|known| *known == name)?;
    Some(place as u32 + 1)
}

impl Side {
    /// Runs a function. No result means that the thread waits, or has another way on.
    pub(crate) fn library_call(&mut self, library: u32, function: u32) -> Option<u32> {
        let [a, b, c, d] = std::array::from_fn(|i| self.cpu.r[A0 + i]);
        let name = KERNEL.get(library as usize - 1).copied().unwrap_or("");
        Some(match (name, function) {
            ("sysmem", 4) => self.allocate(a, b, c),
            ("sysmem", 5) => self.free(a),
            ("sysmem", 6) => crate::side::MEMORY as u32,
            ("sysmem", 7) => self.largest_hole(),
            ("sysmem", 8) => self.all_holes(),
            ("sysmem", 9) => self.block_around(a).map_or(u32::MAX, |(at, _)| at),
            ("sysmem", 10) => self.block_around(a).map_or(u32::MAX, |(_, size)| size),
            ("sysmem", 14) => self.print_call(0),
            ("sysmem", 15) => 0,

            ("loadcore", 4 | 5) => 0,
            ("loadcore", 6) => self.enter_library(a),
            ("loadcore", 7) => self.drop_library(a),
            ("loadcore", 12) => 0,

            ("intrman", 4) => self.add_handler(a, c, d),
            ("intrman", 5) => self.remove_handler(a),
            ("intrman", 6) => {
                self.listen(a, true);
                0
            }
            ("intrman", 7) => {
                let was = self.listen(a, false);
                self.give(b, if was { a } else { error::INTERRUPTS_OFF });
                0
            }
            ("intrman", 8) => self.hold_interrupts(true),
            ("intrman", 9) => self.hold_interrupts(false),
            ("intrman", 14) => {
                // Everything runs in the same mode; the function follows with its arguments.
                self.cpu.pc = a;
                (self.cpu.r[A0], self.cpu.r[A0 + 1], self.cpu.r[A0 + 2]) = (b, c, d);
                return None;
            }
            ("intrman", 17) => {
                let off = self.system.interrupts_off;
                self.give(a, u32::from(!off));
                self.hold_interrupts(true)
            }
            ("intrman", 18) => {
                self.hold_interrupts(a == 0);
                0
            }
            ("intrman", 23) => u32::from(self.system.in_handler()),
            ("intrman", 24) => 1,
            ("intrman", 25) => 0,

            ("dmacman", _) => self.dma_call(function, [a, b, c, d]),
            ("timrman", 4) => self.take_timer(a, b, c),
            ("timrman", _) => self.timer_call(function, [a, b, c, d]),
            ("sysclib", _) => return self.text_call(function, [a, b, c, d]),

            ("heaplib", 4) => self.create_heap(a, b),
            ("heaplib", 5) => {
                self.delete_heap(a);
                0
            }
            ("heaplib", 6) => self.take_from_heap(a, b),
            ("heaplib", 7) => self.give_to_heap(a, b),
            ("heaplib", 8) => self.heap_free(a),

            ("thbase", _) => return self.thread_call(function, [a, b, c, d]),

            ("thevent", 4) => self.create_events(a),
            ("thevent", 5) => self.delete_events(a),
            ("thevent", 6 | 7) => self.set_events(a, b),
            ("thevent", 8 | 9) => self.clear_events(a, b),
            ("thevent", 10) => return self.wait_events([a, b, c, d], true),
            ("thevent", 11) => return self.wait_events([a, b, c, d], false),
            ("thevent", 13 | 14) => self.refer_events(a, b),

            ("thsemap", 4) => self.create_sema(a),
            ("thsemap", 5) => self.delete_sema(a),
            ("thsemap", 6 | 7) => self.signal_sema(a),
            ("thsemap", 8) => return self.wait_sema(a, true),
            ("thsemap", 9) => return self.wait_sema(a, false),
            ("thsemap", 11 | 12) => self.refer_sema(a, b),

            ("thmsgbx", 4) => self.create_box(a),
            ("thmsgbx", 5) => self.delete_box(a),
            ("thmsgbx", 6 | 7) => self.send(a, b),
            ("thmsgbx", 8) => return self.receive(a, b, true),
            ("thmsgbx", 9) => return self.receive(a, b, false),
            ("thmsgbx", 11 | 12) => self.refer_box(a, b),

            ("thfpool" | "thvpool", 4) => self.create_pool(a, name == "thfpool"),
            ("thfpool" | "thvpool", 5) => self.delete_pool(a),
            ("thfpool" | "thvpool", 6) => return self.take_from_pool(a, b, true),
            ("thfpool" | "thvpool", 7 | 8) => return self.take_from_pool(a, b, false),
            ("thfpool" | "thvpool", 9) => self.give_to_pool(a, b),
            ("thfpool" | "thvpool", 11 | 12) => self.refer_pool(a, b),

            ("vblank", 4 | 6) => {
                self.wait_for(super::threads::Wait::Field(0));
                return None;
            }
            ("vblank", 5 | 7) => {
                self.wait_for(super::threads::Wait::Field(1));
                return None;
            }
            ("vblank", 8) => self.add_field_handler([a, b, c, d]),
            ("vblank", 9) => self.remove_field_handler(a, b),

            ("ioman", _) => return self.file_call(function, [a, b, c, d]),
            ("modload", _) => return self.module_call(function, [a, b, c, d]),

            ("stdio", 4) => self.print_call(0),
            ("stdio", 9) => self.print_call(1),
            ("stdio", 6) => {
                self.said.push(a as u8);
                a
            }
            ("stdio", 7) => {
                let text = self.text(a);
                self.said.extend(text.bytes());
                0
            }

            ("sifman", _) => self.link_call(function, [a, b, c, d]),
            ("sifcmd", _) => return self.command_call(function, [a, b, c, d]),
            ("cdvdman", _) => return self.drive_call(function, [a, b, c, d]),
            // Cards prove that they are genuine with secrets that this core does not have.
            // They are taken as genuine without.
            ("secrman", 6) => 1,
            ("secrman", _) => 0,
            ("excepman", _) => 0,
            _ => {
                let from = self.cpu.pc;
                self.note(|| {
                    format!("{name} function {function} from {from:X}: {a:X} {b:X} {c:X} {d:X}")
                });
                0
            }
        })
    }

    fn thread_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> Option<u32> {
        Some(match function {
            4 => self.create_thread(a),
            5 => self.delete_thread(a),
            6 => self.start_thread(a, b, None),
            7 => {
                let data = self.stretch(c, b).to_vec();
                self.start_thread(a, 0, Some(&data))
            }
            8 | 9 => {
                self.exit_thread(function == 9);
                return None;
            }
            10 | 11 => self.terminate_thread(a),
            12 => {
                self.system.threads_stay = true;
                0
            }
            13 => {
                self.system.threads_stay = false;
                0
            }
            14 | 15 => self.change_priority(a, b),
            16 | 17 => self.rotate(a),
            18 | 19 => self.release_wait(a),
            20 => self.own(),
            21 => 0x1000,
            22 | 23 => self.refer_thread(a, b),
            24 => return self.sleep(),
            25 | 26 => self.wake(a),
            27 | 28 => self.cancel_wakeups(a),
            29 | 30 => self.suspend(a),
            31 | 32 => self.resume(a),
            33 => {
                self.cpu.r[super::V0] = 0;
                self.delay(a);
                return None;
            }
            34 => {
                let time = self.time();
                self.give_clock(a, time);
                0
            }
            35 | 36 => self.set_alarm(a, b, c),
            37 | 38 => self.cancel_alarm(a, b),
            39 => {
                self.microseconds(a, b);
                0
            }
            40 => {
                let all = self.clock_at(a) * 1000 / 36_864;
                self.give(b, (all / 1_000_000) as u32);
                self.give(c, (all % 1_000_000) as u32);
                0
            }
            _ => {
                self.note(|| format!("thread function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        })
    }

    /// Holds interrupts back, or no longer; an error if it is so already.
    fn hold_interrupts(&mut self, off: bool) -> u32 {
        let before = std::mem::replace(&mut self.system.interrupts_off, off);
        self.look = true;
        if off && before {
            error::INTERRUPTS_OFF
        } else {
            0
        }
    }

    fn dma_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> u32 {
        let number = a as usize;
        if number >= dma::CHANNELS && !matches!(function, 14..=27) {
            return 0;
        }
        let place = match number {
            0..=6 => 0x1F80_1080 + a * 16,
            _ => 0x1F80_1500 + (a.min(12) - 7) * 16,
        };
        match function {
            4 | 6 | 8 | 10 => self.write_dma(place + (function - 4) * 2, b),
            5 | 7 | 9 | 11 => return self.read_dma(place + (function - 5) * 2),
            14..=27 => {
                const REGISTERS: [u32; 7] =
                    [0x10F0, 0x1570, 0x15F0, 0x10F4, 0x1574, 0x157C, 0x1578];
                let at = 0x1F80_0000 + REGISTERS[(function as usize - 14) / 2];
                if function % 2 == 1 {
                    return self.read_dma(at);
                }
                self.write_dma(at, a);
            }
            // Where, how large a part is and how many there are, and which way.
            28 => {
                let way = self.argument(4) & 1;
                self.write_dma(place, b);
                self.write_dma(place + 4, d << 16 | c & 0xFFFF);
                self.write_dma(place + 8, way | 0x200 | (way ^ 1) << 30);
                return 1;
            }
            32 => {
                let how = self.read_dma(place + 8);
                self.write_dma(place + 8, how | 1 << 24);
            }
            _ => {}
        }
        0
    }

    // ---- libraries of modules ----

    fn enter_library(&mut self, at: u32) -> u32 {
        if self.read32(at) != EXPORTS {
            return error::NO_LIBRARY;
        }
        let version = self.read16(at + 8);
        let name = self.stretch(at + 12, 8).to_vec();
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let name = String::from_utf8_lossy(&name[..end]).into_owned();
        let known = &self.system.libraries;
        if known
            .iter()
            .any(|l| l.name == name && l.version >> 8 == version >> 8)
        {
            return error::LIBRARY_KNOWN;
        }
        let functions = (0..512)
            .map(|i| self.read32(at + 20 + i * 4))
            .take_while(|function| *function != 0)
            .collect();
        self.system.libraries.push(Library {
            at,
            name,
            version,
            functions,
        });
        0
    }

    fn drop_library(&mut self, at: u32) -> u32 {
        let before = self.system.libraries.len();
        self.system.libraries.retain(|library| library.at != at);
        if self.system.libraries.len() == before {
            error::NO_LIBRARY
        } else {
            0
        }
    }

    pub(crate) fn own_gp(&self) -> u32 {
        self.cpu.r[GP]
    }
}
