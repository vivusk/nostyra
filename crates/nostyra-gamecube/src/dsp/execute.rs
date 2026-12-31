//! One instruction: control, moves and constants. Calculations are in `calculate.rs`, what
//! goes on beside them in `beside.rs`.

use super::bus::Bus;
use super::core::{status, Core};

/// Whether an instruction has a second word.
pub fn is_long(code: u16) -> bool {
    match code >> 8 {
        0 => code & 0xE0 == 0x60 || code & 0x80 != 0 && code & 0xE0 != 0xA0,
        2 | 3 => {
            let low = code & 0xFF;
            low & 0x1F == 0 || matches!(low & 0xF0, 0x90 | 0xB0)
        }
        0x11 | 0x16 => true,
        _ => false,
    }
}

impl Core {
    /// `execute`, the quickest way there is.
    #[inline(always)]
    pub(super) fn do_code(&mut self, bus: &mut Bus, code: u16) -> i64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.execute_known(bus, code);
        #[cfg(target_arch = "wasm32")]
        self.execute(bus, code)
    }

    /// Does an instruction whose first word is fetched. Gives the cycles beyond the first.
    pub fn execute(&mut self, bus: &mut Bus, code: u16) -> i64 {
        match code >> 12 {
            0..=2 => return self.control_or_move(bus, code),
            3 => {
                let loaded = self.beside(bus, code & 0x7F);
                self.logic(code);
                self.finish(loaded);
            }
            _ => {
                let loaded = self.beside(bus, code & 0xFF);
                self.calculate(code);
                self.finish(loaded);
            }
        }
        0
    }

    /// Codes that begin with 0 to 2.
    #[inline(always)]
    pub(super) fn control_or_move(&mut self, bus: &mut Bus, code: u16) -> i64 {
        match code >> 12 {
            0 => return self.control(bus, code),
            1 => return self.constants_and_moves(bus, code),
            _ => {}
        }
        let at = self.page << 8 | code & 0xFF;
        if code & 0x0800 == 0 {
            let value = self.read(bus, at);
            self.put_register(0x18 + (code >> 8 & 7) as usize, value);
        } else {
            let from = if code & 0x0400 != 0 {
                0x1C + (code >> 8 & 3) as usize
            } else {
                0x10 + (code >> 8 & 1) as usize
            };
            let value = self.get_register(from);
            self.write(bus, at, value);
        }
        0
    }

    fn call(&mut self, at: u16) {
        self.calls.push(self.pc);
        self.jump(at);
    }

    fn jump(&mut self, at: u16) {
        self.pc = at;
        self.fell_through = false;
    }

    #[inline(always)]
    fn control(&mut self, bus: &mut Bus, code: u16) -> i64 {
        let register = (code & 31) as usize;
        let n = (code & 3) as usize;
        match code {
            0 => {}
            0x0004..=0x0007 => self.step(n, -1),
            0x0008..=0x000B => self.step(n, 1),
            0x000C..=0x000F => self.step(n, (self.ix[n] as i16).wrapping_neg()),
            0x0010..=0x001F => self.step(n, self.ix[(code >> 2 & 3) as usize] as i16),
            0x0021 => self.halted = true,
            0x0040..=0x005F => {
                let count = self.read_register(register);
                return self.repeat(bus, count);
            }
            0x0060..=0x007F => {
                let count = self.read_register(register);
                self.start_loop(count);
                return 1;
            }
            0x0080..=0x009F => {
                let value = self.fetch();
                self.write_register(register, value);
                return 1;
            }
            0x00C0..=0x00DF => {
                let at = self.fetch();
                let value = self.read(bus, at);
                self.write_register(register, value);
                return 1;
            }
            0x00E0..=0x00FF => {
                let at = self.fetch();
                let value = self.read_register(register);
                self.write(bus, at, value);
                return 1;
            }
            0x0200..=0x03FF => return self.with_constant(bus, code),
            // Constants of eight bits.
            0x0400..=0x07FF => {
                let d = (code >> 8 & 1) as usize;
                let value = i64::from(code as i8) << 16;
                if code & 0x0200 == 0 {
                    self.ac[d] = self.sum(self.ac[d], value);
                } else {
                    self.difference(self.ac[d], value);
                }
            }
            0x0800..=0x0FFF => {
                self.put_register(0x18 + (code >> 8 & 7) as usize, code as i8 as u16);
            }
            _ => bus.devices.note(code),
        }
        0
    }

    #[inline(always)]
    fn with_constant(&mut self, bus: &mut Bus, code: u16) -> i64 {
        let d = (code >> 8 & 1) as usize;
        let holds = self.condition(code);
        match code & 0xFF {
            0x10..=0x1F => {
                let n = (code & 3) as usize;
                let value = self.program_word(self.ar[n]);
                self.load_middle(d, value);
                match code >> 2 & 3 {
                    0 => {}
                    1 => self.step(n, -1),
                    2 => self.step(n, 1),
                    _ => self.step_by_index(n),
                }
            }
            kind @ (0x00 | 0x20 | 0x40 | 0x60 | 0x80 | 0xA0 | 0xC0) => {
                let constant = self.fetch();
                let (middle, wide) = (self.middle(d), i64::from(constant as i16) << 16);
                match kind {
                    0x00 => self.ac[d] = self.sum(self.ac[d], wide),
                    0x20 => self.set_middle(d, middle ^ constant),
                    0x40 => self.set_middle(d, middle & constant),
                    0x60 => self.set_middle(d, middle | constant),
                    0x80 => {
                        self.difference(self.ac[d], wide);
                    }
                    0xA0 => self.set_logic_zero(middle & constant == 0),
                    _ => self.set_logic_zero(middle & constant == constant),
                }
                return 1;
            }
            0x70..=0x7F => {
                if !holds {
                    self.skip_instruction();
                }
            }
            0x90..=0x9F => {
                let from = self.pc;
                let to = self.fetch();
                if holds {
                    self.jump(to);
                    if to <= from {
                        self.look_for_waiting();
                    }
                }
                return 1;
            }
            0xB0..=0xBF => {
                let to = self.fetch();
                if holds {
                    self.call(to);
                }
                return 1;
            }
            0xD0..=0xDF => {
                if holds {
                    let to = self.calls.pop();
                    self.jump(to);
                }
            }
            0xF0..=0xFF => {
                if holds {
                    let status = self.values.pop();
                    self.set_status(status);
                    let to = self.calls.pop();
                    self.jump(to);
                }
            }
            // By a number in the other accumulator: to the right.
            0xCA | 0xCB => {
                let by = self.middle(1);
                self.shift(0, (by as i16).wrapping_neg() as u16, code & 1 != 0);
            }
            _ => bus.devices.note(code),
        }
        0
    }

    #[inline(always)]
    fn constants_and_moves(&mut self, bus: &mut Bus, code: u16) -> i64 {
        let register = (code & 31) as usize;
        match code >> 8 & 15 {
            0 => return self.repeat(bus, code & 0xFF),
            1 => {
                self.start_loop(code & 0xFF);
                return 1;
            }
            2 => self.modes &= !(1 << ((code & 7) + 6)),
            3 => self.modes |= 1 << ((code & 7) + 6),
            4 | 5 => {
                let (d, count) = ((code >> 8 & 1) as usize, code & 63);
                // To the right the number is negative.
                let count = if code & 0x40 != 0 && count != 0 {
                    count | 0x40
                } else {
                    count
                };
                self.shift(d, count, code & 0x80 != 0);
            }
            6 => {
                let value = self.fetch();
                self.write(bus, 0xFF00 | code & 0xFF, value);
                return 1;
            }
            7 => {
                if self.condition(code) {
                    let to = self.read_register((code >> 5 & 7) as usize);
                    if code & 16 != 0 {
                        self.call(to);
                    } else {
                        self.jump(to);
                    }
                }
            }
            8..=11 => {
                let n = (code >> 5 & 3) as usize;
                if code & 0x0200 == 0 {
                    let value = self.read(bus, self.ar[n]);
                    self.write_register(register, value);
                } else {
                    let value = self.read_register(register);
                    self.write(bus, self.ar[n], value);
                }
                match code >> 7 & 3 {
                    0 => {}
                    1 => self.step(n, -1),
                    2 => self.step(n, 1),
                    _ => self.step_by_index(n),
                }
            }
            _ => {
                let value = self.read_register(register);
                self.write_register((code >> 5 & 31) as usize, value);
            }
        }
        0
    }

    fn skip_instruction(&mut self) {
        let code = self.fetch();
        self.pc = self.pc.wrapping_add(is_long(code).into());
    }

    /// Does the next instruction many times.
    fn repeat(&mut self, bus: &mut Bus, count: u16) -> i64 {
        let code = self.fetch();
        if matches!(code, 0x0040..=0x005F | 0x1000..=0x10FF) {
            // Nobody knows what a repeated repetition does. No program has one.
            bus.devices.note(code);
            return 0;
        }
        for _ in 0..count {
            self.do_code(bus, code);
        }
        self.instructions += u64::from(count);
        i64::from(count)
    }

    fn start_loop(&mut self, count: u16) {
        let end = self.fetch();
        if count == 0 {
            self.pc = end;
            self.skip_instruction();
            return;
        }
        self.calls.push(self.pc);
        self.loop_ends.push(end);
        self.loop_counts.push(count);
        // The loop's own words are not its end.
        self.fell_through = false;
    }

    pub fn set_logic_zero(&mut self, yes: bool) {
        self.modes = self.modes & !status::LOGIC_ZERO | if yes { status::LOGIC_ZERO } else { 0 };
    }
}
