//! 65816 jumps, calls, interrupts, block moves and processor-mode instructions: the ones
//! that do not depend on the register widths.

use crate::processor::{Bus, Processor};

const COP_NATIVE: u16 = 0xFFE4;
const BRK_NATIVE: u16 = 0xFFE6;
const COP_EMULATION: u16 = 0xFFF4;
const BRK_EMULATION: u16 = 0xFFFE;

impl<B: Bus> Processor<B> {
    #[inline(always)] // one jump table for all opcodes
    pub(crate) fn execute_control(&mut self, opcode: u8) {
        match opcode {
            0x00 => self.software_interrupt(BRK_NATIVE, BRK_EMULATION),
            0x02 => self.software_interrupt(COP_NATIVE, COP_EMULATION),
            0x4C => {
                let target = self.fetch16();
                let backwards = target < self.cpu.pc;
                self.cpu.pc = target;
                if backwards {
                    self.skip_idle_loop();
                }
            }
            0x5C => {
                let target = self.fetch24();
                self.jump_long(target);
            }
            0x6C => {
                let pointer = self.fetch16();
                self.cpu.pc = self.read16_bank0(pointer);
            }
            0x7C => {
                let pointer = self.fetch16().wrapping_add(self.cpu.x);
                self.clock += B::INTERNAL;
                self.cpu.pc = self.read16_program(pointer);
            }
            0xDC => {
                let pointer = self.fetch16();
                let low = self.read16_bank0(pointer);
                let bank = self.read8(u32::from(pointer.wrapping_add(2)));
                self.jump_long(u32::from(low) | u32::from(bank) << 16);
            }
            0x82 => {
                let offset = self.fetch16();
                self.clock += B::INTERNAL;
                self.cpu.pc = self.cpu.pc.wrapping_add(offset);
            }
            0x20 => {
                let target = self.fetch16();
                self.clock += B::INTERNAL;
                self.push16(self.cpu.pc.wrapping_sub(1));
                self.cpu.pc = target;
            }
            0xFC => {
                let pointer = self.fetch16().wrapping_add(self.cpu.x);
                self.clock += B::INTERNAL;
                self.push16(self.cpu.pc.wrapping_sub(1));
                self.cpu.pc = self.read16_program(pointer);
            }
            0x22 => {
                let target = self.fetch24();
                self.clock += B::INTERNAL;
                self.push8((self.cpu.pb >> 16) as u8);
                self.push16(self.cpu.pc.wrapping_sub(1));
                self.jump_long(target);
            }
            0x60 => {
                self.clock += 3 * B::INTERNAL;
                self.cpu.pc = self.pull16().wrapping_add(1);
            }
            0x6B => {
                self.clock += 2 * B::INTERNAL;
                self.cpu.pc = self.pull16().wrapping_add(1);
                self.cpu.pb = u32::from(self.pull8()) << 16;
            }
            0x40 => self.return_from_interrupt(),
            0x44 => self.block_move(0xFFFF),
            0x54 => self.block_move(1),
            0x08 => {
                self.clock += B::INTERNAL;
                self.push8(self.cpu.status());
            }
            0x28 => {
                self.clock += 2 * B::INTERNAL;
                let status = self.pull8();
                self.set_status(status);
            }
            0xC2 => {
                let mask = self.fetch8();
                self.clock += B::INTERNAL;
                self.set_status(self.cpu.status() & !mask);
            }
            0xE2 => {
                let mask = self.fetch8();
                self.clock += B::INTERNAL;
                self.set_status(self.cpu.status() | mask);
            }
            0x58 => {
                self.clock += B::INTERNAL;
                self.set_status(self.cpu.status() & !4);
            }
            0x78 => {
                self.clock += B::INTERNAL;
                self.cpu.irq_off = true;
            }
            0xFB => {
                self.clock += B::INTERNAL;
                std::mem::swap(&mut self.cpu.carry, &mut self.cpu.emulation);
                self.set_status(self.cpu.status());
                self.wrap_stack();
            }
            0xEB => {
                self.clock += 2 * B::INTERNAL;
                self.cpu.a = self.cpu.a.swap_bytes();
                self.set_nz::<true>(self.cpu.a);
            }
            0x1B => {
                self.clock += B::INTERNAL;
                self.cpu.s = self.cpu.a;
                self.wrap_stack();
            }
            0x9A => {
                self.clock += B::INTERNAL;
                self.cpu.s = self.cpu.x;
                self.wrap_stack();
            }
            0x3B => {
                self.clock += B::INTERNAL;
                self.cpu.a = self.cpu.s;
                self.set_nz::<false>(self.cpu.a);
            }
            0x5B => {
                self.clock += B::INTERNAL;
                self.cpu.d = self.cpu.a;
                self.set_nz::<false>(self.cpu.d);
            }
            0x7B => {
                self.clock += B::INTERNAL;
                self.cpu.a = self.cpu.d;
                self.set_nz::<false>(self.cpu.a);
            }
            _ => self.execute_stack(opcode),
        }
    }

    #[inline(always)]
    fn execute_stack(&mut self, opcode: u8) {
        match opcode {
            0x8B => {
                self.clock += B::INTERNAL;
                self.push8((self.cpu.db >> 16) as u8);
            }
            0x4B => {
                self.clock += B::INTERNAL;
                self.push8((self.cpu.pb >> 16) as u8);
            }
            0xAB => {
                self.clock += 2 * B::INTERNAL;
                let bank = self.pull8();
                self.cpu.db = u32::from(bank) << 16;
                self.set_nz::<true>(u16::from(bank));
            }
            0x0B => {
                self.clock += B::INTERNAL;
                self.push16(self.cpu.d);
            }
            0x2B => {
                self.clock += 2 * B::INTERNAL;
                self.cpu.d = self.pull16();
                self.set_nz::<false>(self.cpu.d);
            }
            0xF4 => {
                let value = self.fetch16();
                self.push16(value);
            }
            0xD4 => {
                let pointer = self.at_dp() as u16;
                let value = self.read16_bank0(pointer);
                self.push16(value);
            }
            0x62 => {
                let offset = self.fetch16();
                self.clock += B::INTERNAL;
                self.push16(self.cpu.pc.wrapping_add(offset));
            }
            0xCB => {
                self.clock += 2 * B::INTERNAL;
                self.waiting = true;
                self.request_event_check();
            }
            // $DB: STP halts the processor until reset.
            _ => {
                self.stopped = true;
                self.request_event_check();
            }
        }
    }

    fn read16_program(&mut self, addr: u16) -> u16 {
        let low = self.read8(self.cpu.pb | u32::from(addr));
        let high = self.read8(self.cpu.pb | u32::from(addr.wrapping_add(1)));
        u16::from_le_bytes([low, high])
    }

    fn jump_long(&mut self, target: u32) {
        self.cpu.pc = target as u16;
        self.cpu.pb = target & 0xFF_0000;
    }

    /// Changing I can unmask a waiting IRQ, so the run loop must look again.
    fn set_status(&mut self, status: u8) {
        let was_off = self.cpu.irq_off;
        self.cpu.set_status(status);
        if was_off && !self.cpu.irq_off {
            self.request_event_check();
        }
    }

    #[cold]
    fn software_interrupt(&mut self, native: u16, emulation: u16) {
        self.fetch8();
        let vector = if self.cpu.emulation {
            emulation
        } else {
            native
        };
        self.enter_interrupt(vector, self.cpu.status());
    }

    /// Pushes the return state and jumps through `vector`.
    pub(crate) fn enter_interrupt(&mut self, vector: u16, status: u8) {
        if !self.cpu.emulation {
            self.push8((self.cpu.pb >> 16) as u8);
        }
        self.push16(self.cpu.pc);
        self.push8(status);
        self.cpu.irq_off = true;
        self.cpu.decimal = false;
        self.cpu.pb = 0;
        self.cpu.pc = B::read_vector(self, vector);
    }

    #[inline(never)]
    fn return_from_interrupt(&mut self) {
        self.clock += 2 * B::INTERNAL;
        let status = self.pull8();
        self.cpu.pc = self.pull16();
        if !self.cpu.emulation {
            self.cpu.pb = u32::from(self.pull8()) << 16;
        }
        self.set_status(status);
    }

    /// MVN / MVP: one byte per execution; the instruction repeats until A underflows.
    #[inline(never)]
    fn block_move(&mut self, step: u16) {
        let target = u32::from(self.fetch8()) << 16;
        let source = u32::from(self.fetch8()) << 16;
        self.cpu.db = target;
        let value = self.read8(source | u32::from(self.cpu.x));
        self.write8(target | u32::from(self.cpu.y), value);
        self.clock += 2 * B::INTERNAL;
        self.cpu.x = self.cpu.x.wrapping_add(step);
        self.cpu.y = self.cpu.y.wrapping_add(step);
        self.cpu.apply_index_width();
        self.cpu.a = self.cpu.a.wrapping_sub(1);
        if self.cpu.a != 0xFFFF {
            self.cpu.pc = self.cpu.pc.wrapping_sub(3);
        }
    }
}
