//! The system's calls by their numbers.

use super::interrupts::Source;
use super::threads::state;
use super::THREAD_END;
use crate::console::Console;
use crate::ee::cpu::status;

const FAILED: u32 = u32::MAX;

impl Console {
    /// Runs a call; `quiet` ones come from handlers. Gives the result, unless it is not
    /// known yet or written already.
    pub(super) fn system_call(&mut self, number: u32, quiet: bool) -> Option<u32> {
        let [a, b, c, d] = std::array::from_fn(|i| self.argument(i));
        // The calls for handlers have numbers of their own, next to the others.
        let number = match number {
            0x1A..=0x1D if quiet => number - 6,
            0x1E if quiet => 0x18,
            0x1F if quiet => 0x19,
            0x26 | 0x2A | 0x2C | 0x2E | 0x31 | 0x34 | 0x36 | 0x38 | 0x3A | 0x43 | 0x46 | 0x48
                if quiet =>
            {
                number - 1
            }
            _ => number,
        };
        Some(match number {
            // Resets parts of the machine; nothing here is in a state that needs it.
            0x01 => 0,
            0x02 => self.set_screen_mode(a, b, c),
            0x04 | 0x05 => {
                self.note(|| "the program ended itself".into());
                self.halted = true;
                return None;
            }
            0x06 => {
                let path = self.text(a);
                let arguments = self.texts(c, b);
                self.run_other(&path, arguments);
                return None;
            }
            0x07 => {
                let arguments = self.texts(d, c);
                self.start_program(a, b, arguments);
                return None;
            }
            0x10 => self.add_handler(Source::Line(a), b, c, d),
            0x11 => self.kernel.remove_handler(Source::Line(a), b),
            0x12 => self.add_handler(Source::Channel(a), b, c, d),
            0x13 => self.kernel.remove_handler(Source::Channel(a), b),
            0x14 | 0x15 => {
                let old = self.loose.mask;
                let bit = 1 << (a & 31);
                self.loose.mask = if number == 0x14 {
                    old | bit
                } else {
                    old & !bit
                };
                self.look_soon();
                u32::from(old != self.loose.mask)
            }
            0x16 | 0x17 => {
                let old = self.dma.stat;
                let bit = 1 << (16 + (a & 15));
                self.dma.stat = if number == 0x16 {
                    old | bit
                } else {
                    old & !bit
                };
                self.look_soon();
                u32::from(old != self.dma.stat)
            }
            0x18 | 0xFC | 0xFE => self.set_alarm(a, b, c),
            0x19 | 0xFD | 0xFF => self.release_alarm(a),
            0x20 => self.create_thread(a),
            0x21 => match self.kernel.thread(a).map(|thread| thread.status) {
                Some(state::DORMANT) => {
                    self.kernel.threads[a as usize] = None;
                    a
                }
                _ => FAILED,
            },
            0x22 => return self.told(|console| console.start_thread(a, b)),
            0x23 | 0x24 => {
                let id = self.own_id(0);
                self.end_thread(id, number == 0x24);
                return None;
            }
            0x25 => return self.told(|console| console.end_thread(a, false)),
            0x29 => return self.told(|console| console.change_priority(a, b)),
            0x2B => return self.told(|console| console.rotate(a)),
            0x2D => return self.told(|console| console.release_wait(a)),
            0x2F => self.own_id(0),
            0x30 => self.refer_thread(a, b),
            0x32 => return self.sleep(),
            0x33 => return self.told(|console| console.wake(a)),
            0x35 => self.cancel_wakeups(a),
            0x37 => return self.told(|console| console.suspend(a)),
            0x39 => return self.told(|console| console.go_on(a)),
            0x3C => self.setup_main(a, [b, c], d),
            0x3D => {
                self.kernel.heap_end = if b == u32::MAX {
                    self.kernel.main_stack[0]
                } else {
                    a.wrapping_add(b)
                };
                self.kernel.heap_end
            }
            0x3E => self.kernel.heap_end,
            0x40 => self.create_sema(a),
            0x41 => return self.told(|console| console.delete_sema(a)),
            0x42 => return self.told(|console| console.signal_sema(a)),
            0x44 => return self.wait_sema(a),
            0x45 => self.poll_sema(a),
            0x47 => self.refer_sema(a, b),
            0x4A => {
                self.kernel.os_settings = self.read32(a);
                0
            }
            0x4B => {
                self.write32(a, self.kernel.os_settings);
                0
            }
            // The translation of addresses is fixed.
            0x55..=0x58 | 0x82 => 0,
            0x5C | 0x5E => self.kernel.switch_handler(b, true),
            0x5D | 0x5F => self.kernel.switch_handler(b, false),
            0x63 => self.cpu.cop0[a as usize & 31],
            0x64 | 0x68 => {
                if a & 2 != 0 || number == 0x68 {
                    self.code_changed();
                }
                0
            }
            0x66 | 0x67 | 0x6E | 0x6F => 0,
            0x6B => 0,
            0x70 => self.gs.private.imr as u32,
            0x71 => {
                let old = self.gs.private.imr;
                self.gs.private.imr = u64::from(a);
                old as u32
            }
            0x73 => {
                self.kernel.vblank_flags = [a, b];
                0
            }
            0x74 => {
                self.write32(super::CALL_TABLE + (a & 0x1FF) * 4, b);
                0
            }
            0x76 => FAILED,
            0x77 => self.send_to_side(a, b),
            0x78 => {
                self.side_may_send();
                0
            }
            0x79 => self.set_side_register(a, b),
            0x7A => self.side_register(a),
            0x7C => self.development_call(a, b),
            0x7E => 0,
            0x7F => crate::bus::RAM_BYTES as u32,
            _ => {
                let pc = self.cpu.pc;
                self.note(|| format!("call {number:02X} (quiet {quiet}) before {pc:08X}"));
                0
            }
        })
    }

    /// Calls after which another thread may run: they wrote their result themselves, but
    /// not if they failed or nothing changed.
    fn told(&mut self, call: impl FnOnce(&mut Self) -> u32) -> Option<u32> {
        let before = (self.kernel.running, self.kernel.in_handler());
        let result = call(self);
        ((self.kernel.running, self.kernel.in_handler()) == before).then_some(result)
    }

    /// Texts that a list of `count` addresses names.
    fn texts(&mut self, list: u32, count: u32) -> Vec<String> {
        (0..count.min(16))
            .map(|i| {
                let at = self.read32(list.wrapping_add(i * 4));
                self.text(at)
            })
            .collect()
    }

    fn set_screen_mode(&mut self, interlaced: u32, mode: u32, field: u32) -> u32 {
        self.gs.private.smode2 = u64::from(interlaced & 1 | (field & 1) << 1);
        match mode {
            2 => self.pal = false,
            3 => self.pal = true,
            // 480p, 1080i, 720p and the ones for monitors: their timing is not there yet, so
            // the old one stays.
            _ => self.note(|| format!("NOT DONE: screen mode {mode:X}, runs with the old timing")),
        }
        self.note(|| format!("screen mode {mode}, interlaced {interlaced}, frame mode {field}"));
        0
    }

    /// The main thread's stack and arguments. Gives the stack pointer.
    fn setup_main(&mut self, gp: u32, [stack, size]: [u32; 2], arguments: u32) -> u32 {
        let base = if stack == u32::MAX {
            (crate::bus::RAM_BYTES as u32).wrapping_sub(size)
        } else {
            stack
        };
        self.kernel.main_stack = [base, size];
        if let Some(Some(thread)) = self.kernel.threads.get_mut(1) {
            (thread.stack, thread.stack_size, thread.gp) = (base, size, gp);
        }
        self.cpu.set32(28, gp);
        self.cpu.set32(31, THREAD_END);
        // Their number, sixteen addresses, the texts.
        let texts = std::mem::take(&mut self.kernel.arguments);
        if arguments != 0 {
            self.write32(arguments, texts.len().min(16) as u32);
            let mut at = arguments.wrapping_add(4 + 16 * 4);
            for (i, text) in texts.iter().take(16).enumerate() {
                self.write32(arguments.wrapping_add(4 + i as u32 * 4), at);
                for byte in text.bytes().chain([0]).take(200) {
                    self.write8(at, byte);
                    at = at.wrapping_add(1);
                }
            }
        }
        self.kernel.arguments = texts;
        self.cpu.cop0[12] |= status::EIE | status::IE;
        (base.wrapping_add(size) & !15).wrapping_sub(0x100)
    }

    /// Calls of the development machines; one of them writes a message. The others fail, as
    /// there is no such machine: programs then do without.
    fn development_call(&mut self, call: u32, at: u32) -> u32 {
        if call == 0x10 {
            let from = self.read32(at);
            let text = self.text(from);
            self.said.extend_from_slice(text.as_bytes());
            return 0;
        }
        FAILED
    }
}
