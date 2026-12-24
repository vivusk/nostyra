//! The whole machine.

use crate::bus::{Bus, WRAM_BANK};
use crate::cartridge::{Cartridge, ROM_BANK};
use crate::cpu_opcodes::{run, Stop};
use crate::cpu_registers::Registers;
use crate::ppu::{HEIGHT, VRAM_BANK, WIDTH};
use crate::ppu_timing::FRAME;
use crate::register_copy::{RegisterCopy, REGISTERS};

/// Clocks it takes to change to normal and to double speed. The divider stands still.
const SPEED_CHANGE: [u64; 2] = [65532, 65544];

pub struct Console {
    pub(crate) cpu: Registers,
    pub(crate) bus: Bus,
    /// Asleep after STOP until a button is pressed, or hung for good.
    pub(crate) stopped: bool,
    pub(crate) hung: bool,
    /// The byte after HALT is read twice.
    pub(crate) repeat_byte: bool,
    /// Not part of the state.
    pub(crate) registers: RegisterCopy,
}

impl Console {
    pub fn new(cartridge: &Cartridge) -> Self {
        let mut console = Self {
            cpu: Registers::default(),
            bus: Bus::new(cartridge),
            stopped: false,
            hung: false,
            repeat_byte: false,
            registers: [0; REGISTERS + 1],
        };
        console.start_up();
        console.copy_registers();
        console
    }

    /// The reset button: cartridge RAM and clock stay.
    pub fn reset(&mut self) {
        self.cpu = Registers::default();
        (self.stopped, self.hung, self.repeat_byte) = (false, false, false);
        self.bus.reset();
        self.start_up();
        self.copy_registers();
    }

    pub fn is_color(&self) -> bool {
        self.bus.color
    }

    /// Runs one frame. Without `render` the picture is not drawn.
    pub fn run_frame(&mut self, buttons: u8, render: bool) {
        self.play_frame(buttons, render);
        self.copy_registers();
    }

    pub(crate) fn play_frame(&mut self, buttons: u8, render: bool) {
        let start = self.bus.clock;
        self.bus.ppu.begin_frame(render);
        self.bus.set_buttons(buttons);
        if self.stopped && self.bus.button_inputs() != 0xF {
            self.stopped = false;
        }
        self.bus.frame_end = start + FRAME;
        self.bus.frame_done = false;
        self.bus.reschedule();
        while !self.bus.frame_done {
            self.step();
        }
        self.bus.sound.finish(self.bus.clock);
    }

    /// Runs up to the next event, or handles one.
    pub(crate) fn step(&mut self) {
        let bus = &mut self.bus;
        if bus.pending_irqs() != 0 {
            if std::mem::take(&mut bus.halted) {
                bus.wake_block_copy();
            }
            if bus.ime && !self.stopped && !self.hung {
                self.interrupt();
                return;
            }
        }
        if bus.halted || self.stopped || self.hung {
            // Nothing happens before the next event; the processor's cycles go on. An
            // interrupt that finds nobody to take it is no event.
            let next = if bus.next_event <= bus.clock {
                bus.frame_end
            } else {
                bus.next_event
            };
            let gap = next.saturating_sub(bus.clock);
            // Waking up takes a moment, too.
            let extra = bus.wake_delay();
            bus.clock += (gap + extra).next_multiple_of(bus.cycle);
        } else {
            let repeat = std::mem::take(&mut self.repeat_byte);
            let stop = run(&mut self.cpu, bus, repeat);
            self.handle(stop);
        }
        if self.bus.clock >= self.bus.next_event {
            self.bus.run_events();
        }
    }

    fn handle(&mut self, stop: Stop) {
        let bus = &mut self.bus;
        match stop {
            Stop::Event => {}
            Stop::Hang => self.hung = true,
            Stop::EnableInterrupts => {
                // One more instruction, then interrupts are on, unless it was DI.
                bus.enabling = true;
                bus.single_step = true;
                bus.reschedule();
                let stop = run(&mut self.cpu, bus, false);
                bus.single_step = false;
                if std::mem::take(&mut bus.enabling) {
                    self.bus.ime = true;
                }
                self.bus.reschedule();
                if stop == Stop::Halt && self.bus.ime && self.bus.pending_irqs() != 0 {
                    // The interrupt comes first and returns to HALT.
                    self.cpu.pc = self.cpu.pc.wrapping_sub(1);
                } else if stop != Stop::EnableInterrupts {
                    self.handle(stop);
                }
            }
            Stop::Halt => {
                bus.settle_picture(bus.clock);
                if bus.pending_irqs() == 0 {
                    bus.halted = true;
                } else if !bus.ime {
                    self.repeat_byte = true;
                }
            }
            Stop::Sleep if bus.speed_armed => {
                bus.restart_divider(bus.clock);
                bus.speed_armed = false;
                let speed = bus.timer.speed ^ 1;
                let pause = SPEED_CHANGE[usize::from(speed & 1)];
                bus.timer.change_speed(pause - 4);
                bus.serial.follow_timer(&bus.timer);
                bus.cycle = 4 >> speed;
                bus.ppu.fast = bus.cycle == 2;
                bus.clock += pause;
                bus.reschedule();
            }
            Stop::Sleep => {
                bus.restart_divider(bus.clock);
                bus.reschedule();
                self.stopped = bus.button_inputs() == 0xF;
            }
        }
    }

    fn interrupt(&mut self) {
        let bus = &mut self.bus;
        bus.ime = false;
        let mut clock = bus.clock + 2 * bus.cycle;
        let [low, high] = self.cpu.pc.to_le_bytes();
        self.cpu.sp = self.cpu.sp.wrapping_sub(1);
        clock = bus.write(self.cpu.sp, high, clock) + bus.cycle;
        // The first write can hit the enable register and take the interrupt back.
        let pending = bus.pending_irqs();
        self.cpu.sp = self.cpu.sp.wrapping_sub(1);
        clock = bus.write(self.cpu.sp, low, clock) + 2 * bus.cycle;
        self.cpu.pc = if pending == 0 {
            0
        } else {
            let index = pending.trailing_zeros();
            bus.irq_flags &= !(1 << index);
            0x40 + 8 * index as u16
        };
        bus.clock = clock;
        bus.reschedule();
    }

    pub fn picture(&self) -> &[u32] {
        &self.bus.ppu.pixels[..WIDTH * HEIGHT]
    }

    pub fn audio(&mut self) -> &mut Vec<i16> {
        self.bus.sound.samples()
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.bus.sound.set_muted(muted);
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        self.bus.cartridge_ram()
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        self.bus.wram()
    }

    /// All memory and its address. Which banks the game has chosen does not matter: ROM is
    /// the first 32 KiB of the file, video memory bank 0, both as in mGBA. RAM that the game
    /// can only switch to has an address beyond the console's 64 KiB: work RAM from bank 2
    /// on, cartridge RAM from bank 1 on. Blocks never move, and are only for reading.
    pub fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        const RAM_BANK: usize = 0x2000;
        let bus = &mut self.bus;
        for bank in 0..2 {
            let at = bank * ROM_BANK;
            add(at as u32, &mut bus.mem[bus.file_start + at..][..ROM_BANK]);
        }
        add(0x8000, &mut bus.ppu.vram[..VRAM_BANK]);
        for (bank, ram) in bus.cartridge_ram().chunks_mut(RAM_BANK).enumerate() {
            let start = if bank == 0 { 0xA000 } else { 0x1_4000 };
            add((start + bank * RAM_BANK) as u32, ram);
        }
        for (bank, ram) in bus.wram().chunks_mut(WRAM_BANK).enumerate() {
            let start = if bank < 2 { 0xC000 } else { 0xE000 };
            add((start + bank * WRAM_BANK) as u32, ram);
        }
        add(0xFE00, &mut bus.ppu.oam);
        let (registers, irq_enable) = self.registers.split_at_mut(REGISTERS);
        add(0xFF00, registers);
        // Before high RAM, whose block frontends round up to 128 bytes.
        add(0xFFFF, irq_enable);
        add(0xFF80, &mut bus.hram);
    }

    /// The 48 bytes of a cartridge clock; empty without one.
    pub fn clock_memory(&mut self) -> &mut [u8] {
        self.bus
            .mapper
            .clock
            .as_mut()
            .map_or(&mut [], |c| c.block())
    }

    /// Brings cartridge clocks to the given Unix time, or one frame further without it.
    pub fn update_clocks(&mut self, now: Option<u64>) {
        self.bus.mapper.update_clocks(now, FRAME);
    }

    pub fn needs_time(&self) -> bool {
        self.bus.mapper.needs_time()
    }

    /// How the player holds a console with a tilt sensor.
    pub fn tilt(&mut self, x: i8, y: i8) {
        self.bus.mapper.tilt.tilt(x, y);
    }
}
