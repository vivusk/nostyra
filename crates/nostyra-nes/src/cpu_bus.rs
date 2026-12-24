//! The CPU's side of the console: memory and registers.

use nostyra_cpu_6502::{Bus as CpuBus, Cpu};

use crate::boards::{PpuAccess, Timer};
use crate::console::{Bus, NEVER, NMI};
use crate::ppu::NMI_ON;

impl CpuBus for Bus {
    const DECIMAL: bool = false;

    #[inline(always)]
    fn deadline(&self) -> i32 {
        self.next_event
    }

    #[inline(always)]
    fn code(&mut self, pc: u16) -> u32 {
        self.map.code(pc)
    }

    #[inline(always)]
    fn read(&mut self, address: u16, clock: i32) -> u8 {
        match self.map.get(address) {
            Some(value) => value,
            None => self.read_register(address, clock),
        }
    }

    #[inline(always)]
    fn write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        if let Some(byte) = self.map.get_mut(address) {
            *byte = value;
            return clock;
        }
        self.write_register(address, value, clock)
    }

    #[inline(always)]
    fn read_zero_page(&mut self, address: u8, _clock: i32) -> u8 {
        self.map.zero_page(address)
    }

    #[inline(always)]
    fn write_zero_page(&mut self, address: u8, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        *self.map.zero_page_mut(address) = value;
        clock
    }

    #[inline(always)]
    fn read_stack(&mut self, pointer: u8, _clock: i32) -> u8 {
        self.map.stack(pointer)
    }

    #[inline(always)]
    fn write_stack(&mut self, pointer: u8, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        *self.map.stack_mut(pointer) = value;
        clock
    }

    #[inline(always)]
    fn dummy_read(&mut self, address: u16, clock: i32) {
        if (0x2000..0x6000).contains(&address) {
            self.read_register(address, clock);
        }
    }

    #[inline(always)]
    fn dummy_write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        if address < 0x2000 {
            return clock;
        }
        let clock = self.write(address, value, clock);
        self.dummy_write_at = clock;
        clock
    }

    #[inline(always)]
    fn jumped_back(&mut self, cpu: Cpu, clock: i32) -> i32 {
        self.skip_idle_loop(cpu, clock)
    }

    fn irq_enabled(&mut self, clock: i32, after_next: bool) {
        if self.irq() {
            self.next_event = clock + i32::from(after_next);
        }
    }

    fn irq_disabled(&mut self, clock: i32) {
        if self.irq() || self.next_event <= clock {
            self.next_event = self.next_event.min(clock);
            self.irq_let_through = true;
        }
    }

    #[inline(always)]
    fn branched(&mut self, clock: i32) {
        if self.next_event == clock {
            self.next_event += 1;
        }
    }

    fn vector(&mut self, vector: u16, clock: i32) -> u16 {
        /// Cycles before the end of the sequence at which the vector is chosen.
        const CHOSEN: i32 = 3;
        self.see_vblank(clock - CHOSEN);
        // The handler's first instruction runs before the next interrupt. Events are still
        // looked at before it: it may be a BRK again, and so on for ever.
        self.one_more = self.next_event <= clock;
        if self.nmi_at <= clock - CHOSEN {
            self.nmi_at = NEVER;
            return NMI;
        }
        vector
    }
}

impl Bus {
    #[inline(never)]
    fn read_register(&mut self, address: u16, clock: i32) -> u8 {
        let read_at = self.after_sound(clock);
        if self.sound_repeats_read(clock) {
            // Controllers take reads without a pause between them for one.
            let repeats = if address >= 0x4016 {
                1
            } else {
                read_at - clock - 1
            };
            for repeat in 0..repeats {
                self.read_at(address, clock + repeat);
            }
        }
        self.read_at(address, read_at)
    }

    fn read_at(&mut self, address: u16, clock: i32) -> u8 {
        // Nothing answers: the bus still holds the last byte of the instruction, which is
        // the high byte of the address.
        let open_bus = (address >> 8) as u8;
        match address {
            0x2000..=0x3FFF if address & 7 == 2 => {
                let dot = self.clocks.dot(clock);
                self.idle.status_read.get_or_insert(dot);
                self.read_ppu_status(clock)
            }
            0x2000..=0x3FFF => {
                self.idle.dirty = true;
                self.sync_ppu(clock);
                let value = self.ppu.read_register(address);
                self.ppu_changed(clock);
                value
            }
            0x4015 => {
                self.idle.dirty = true;
                self.sync_apu(clock);
                let value = self.apu.read_status() | open_bus & 0x20;
                self.replan(clock);
                value
            }
            0x4016 | 0x4017 => {
                self.idle.dirty = true;
                let port = usize::from(address & 1);
                self.controllers.read(port) | open_bus & 0xE0
            }
            0x4020.. => {
                self.idle.dirty = true;
                self.read_board(address, clock).unwrap_or(open_bus)
            }
            _ => open_bus,
        }
    }

    fn read_ppu_status(&mut self, clock: i32) -> u8 {
        self.see_vblank(clock - 1);
        let dot = self.dot(clock);
        let value = self.ppu.read_status(dot.min(self.ppu.frame_dots));
        if (self.ppu.vblank_at..self.ppu.vblank_at + 3).contains(&dot) {
            // The CPU may miss the interrupt now.
            self.idle.dirty = true;
        }
        value
    }

    fn read_board(&mut self, address: u16, clock: i32) -> Option<u8> {
        self.sync_board(clock);
        if self.wants_ppu {
            self.sync_ppu(clock);
            let value = self
                .board
                .ppu_access(PpuAccess::Read(address), &mut self.ppu);
            self.replan(clock);
            if value.is_some() {
                return value;
            }
        }
        let value = self.board.read(address);
        if self.timer != Timer::None {
            self.replan(clock);
        }
        value.or_else(|| {
            self.sync_apu(clock);
            self.expansion.read(address)
        })
    }

    #[inline(never)]
    fn write_register(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        let again = clock == self.dummy_write_at.wrapping_add(1);
        if address == 0x4014 {
            return self.transfer_sprites(value, clock);
        }
        // The CPU adds what the sound costs after the instruction.
        let end = clock;
        let clock = self.after_sound(clock - 1) + 1;
        self.write_at(address, value, clock, again);
        end
    }

    fn write_at(&mut self, address: u16, value: u8, clock: i32, again: bool) {
        match address {
            0x2000..=0x3FFF => self.write_ppu(address, value, clock),
            0x4016 => self.controllers.write(value),
            0x4000..=0x4017 => {
                self.sync_apu(clock);
                let odd = (clock + self.parity) & 1 != 0;
                self.apu.write(address, value, clock, odd);
                self.replan(clock);
            }
            0x4020.. => self.write_board(address, value, clock, again),
            _ => {}
        }
    }

    fn write_ppu(&mut self, address: u16, value: u8, clock: i32) {
        self.see_vblank(clock - 1);
        self.sync_ppu(clock);
        let nmi_was_on = self.ppu.control & NMI_ON != 0;
        self.ppu.write_register(address, value);
        if self.wants_ppu && address & 7 < 2 {
            self.sync_board(clock);
            let access = PpuAccess::Write(0x2000 | address & 7, value);
            self.board.ppu_access(access, &mut self.ppu);
            self.show_banks();
        }
        if address & 7 == 0 && self.vblank_seen {
            // Allowing the NMI during the vertical blank causes one at once.
            let vblank = self.ppu.vblank && self.ppu.pos <= self.ppu.pre_render;
            if !nmi_was_on && value & NMI_ON != 0 && vblank {
                self.nmi_at = self.nmi_at.min(clock);
                self.next_event = self.next_event.min(clock + 1);
            }
        }
        self.ppu_changed(clock);
    }

    /// The PPU will reach some things earlier or later than planned.
    #[inline(always)]
    fn ppu_changed(&mut self, clock: i32) {
        if matches!(self.timer, Timer::Rises | Timer::Lines) {
            self.sync_board(clock);
            self.replan(clock);
        }
    }

    fn write_board(&mut self, address: u16, value: u8, clock: i32, again: bool) {
        let value = if self.has_conflicts {
            value & self.map.get(address).unwrap_or(0xFF)
        } else {
            value
        };
        self.map.write_watched(address, value);
        self.sync_board(clock);
        if self.expansion.is_some() {
            self.sync_apu(clock);
            self.expansion.write(address, value, clock);
        }
        if self.wants_ppu {
            self.sync_ppu(clock);
            self.board
                .ppu_access(PpuAccess::Write(address, value), &mut self.ppu);
        }
        self.board.write(address, value, again);
        self.check_timer(clock);
        self.board.banks(&mut self.banks);
        self.map.install(&self.banks);
        if self.ppu.sees_other_banks(&self.banks) {
            self.sync_ppu(clock);
            self.ppu.install(&self.banks);
        }
        if self.timer != Timer::None {
            self.replan(clock);
        }
    }

    /// Plans again in the middle of an instruction. An interrupt line that is down already
    /// is noticed after it.
    fn replan(&mut self, clock: i32) {
        self.clock = clock;
        self.plan();
        if self.irq() {
            self.next_event = self.next_event.min(clock + 1);
        }
    }

    /// Copies a page to the PPU's sprite memory, for which the CPU stops.
    fn transfer_sprites(&mut self, page: u8, clock: i32) -> i32 {
        // The CPU looked for interrupts before it stopped, and will again after the next
        // instruction.
        self.one_more = self.next_event > clock || self.only_sound_is_due(clock);
        self.sync_ppu(clock);
        self.sync_apu(clock);
        self.ppu.before_change();
        // Once the picture begins, sprite memory does not take the rest.
        const LONGEST: i32 = 514;
        let late = self.ppu.rendering() && self.clocks.dot(clock + LONGEST) > self.ppu.pre_render;
        for low in 0..=255 {
            if late {
                self.sync_ppu(clock + 3 + 2 * i32::from(low));
            }
            let address = u16::from_le_bytes([low, page]);
            let value = match self.map.get(address) {
                Some(value) => value,
                None => self.read_register(address, clock),
            };
            self.ppu.write_oam(value);
        }
        self.ppu_changed(clock);
        let end = self.sprite_dma_end(clock);
        self.next_event = self.next_event.min(end);
        end
    }
}
