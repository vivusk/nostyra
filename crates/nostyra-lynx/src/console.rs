//! The whole machine and its main loop.

use crate::boot;
use crate::bus::{Bus, Ram, RAM_SIZE};
use crate::cartridge::Content;
use crate::cpu::Cpu;
use crate::eeprom::Eeprom;
use crate::picture::{Rotation, Screen};
use crate::timers::NEVER;

/// Ticks in a frame of the usual display timing: 105 lines of 159 microseconds.
pub const FRAME: i64 = 105 * 159 * 16;
/// How far a frame may be stretched or shortened to end together with the game's.
const TOLERANCE: i64 = FRAME / 250;

/// The clock starts here, so that no time is negative.
const START: i64 = 16;

pub struct Console {
    pub cpu: Cpu,
    pub bus: Bus,
    pub clock: i64,
    program: Option<crate::cartridge::Program>,
    pub(crate) screen: Screen,
}

impl Console {
    pub fn new(content: Content) -> Self {
        let mut console = Self {
            cpu: Cpu::default(),
            bus: Bus::new(content.cartridge, content.eeprom.map(Eeprom::new)),
            clock: START,
            program: content.program,
            screen: Screen::new(content.rotation),
        };
        console.start();
        console
    }

    /// Switches the console off and on again. What the cartridge keeps, stays.
    pub fn reset(&mut self) {
        let cartridge = std::mem::take(&mut self.bus.rom_cartridge);
        let eeprom = self.bus.eeprom.take();
        let mut bus = Bus::new(cartridge, eeprom);
        // The memory must not move: the host holds a pointer to it.
        std::mem::swap(&mut bus.ram, &mut self.bus.ram);
        bus.ram.fill(0);
        std::mem::swap(&mut bus.synth, &mut self.bus.synth);
        bus.synth.resume(START);
        self.bus = bus;
        self.cpu = Cpu::default();
        self.clock = START;
        self.start();
    }

    /// Leaves everything the way the boot ROM does.
    fn start(&mut self) {
        let bus = &mut self.bus;
        bus.video.address = 0x2000;
        // The display is on, in color and with four bits for a pixel.
        bus.video.control = 0x0D;
        bus.video.palette = [0xFF; crate::video::PALETTE];
        for pen in [0, 14] {
            bus.video.palette[pen] = 0;
            bus.video.palette[pen + 16] = 0;
        }
        bus.sound.set_level(&mut bus.synth, self.clock);
        self.cpu.s = 0xFF;
        self.cpu.irq_off = true;
        self.cpu.y = 2;
        if let Some(program) = &self.program {
            let at = usize::from(program.address);
            bus.ram[at..at + program.code.len()].copy_from_slice(&program.code);
            self.cpu.pc = program.address;
        } else {
            self.cpu.pc = boot::RESTART;
            bus.boot_rom_call(&mut self.cpu, self.clock);
        }
        bus.reschedule();
    }

    pub fn rotation(&self) -> Rotation {
        self.screen.rotation
    }

    pub fn hold_buttons(&mut self, joystick: u8, switches: u8) {
        self.bus.buttons = [joystick, switches];
    }

    pub fn set_muted(&mut self, muted: bool) {
        let bus = &mut self.bus;
        if bus.synth.muted && !muted {
            bus.synth.muted = false;
            bus.synth.resume(self.clock);
            bus.play_sound(self.clock);
            bus.sound.set_level(&mut bus.synth, self.clock);
        }
        bus.synth.muted = muted;
    }

    /// Runs for a frame. If `draw` is not set the picture stays as it is.
    pub fn run_frame(&mut self, draw: bool) {
        let end = self.end_of_frame();
        self.bus.frame_end = end;
        self.run(end);
        self.bus.play_sound(self.clock);
        self.bus.synth.finish(self.clock);
        if draw {
            self.screen.update(&self.bus.video);
        }
    }

    /// Frames all last equally long, however long the game's are; so its speed is right
    /// whatever it does to its timers. But if the two are almost the same, they are kept in
    /// step: every one of the game's frames is then shown once.
    fn end_of_frame(&self) -> i64 {
        let start = self.bus.frame_end.max(self.clock - FRAME);
        let end = start + FRAME;
        let frame = &self.bus.timers.counters[2];
        if frame.next >= NEVER || (frame.period - FRAME).abs() > TOLERANCE {
            return end;
        }
        // The last borrow of timer 2 before the middle of the next frame.
        let after = end + frame.period / 2 - frame.next;
        let nearest = frame.next + after.div_euclid(frame.period) * frame.period;
        nearest.clamp(end - TOLERANCE, end + TOLERANCE)
    }

    pub(crate) fn run(&mut self, end: i64) {
        let bus = &mut self.bus;
        let mut clock = self.clock;
        loop {
            let instruction_end = clock;
            if clock >= bus.next_event {
                bus.run_events(clock);
            }
            if clock >= end {
                break;
            }
            if clock >= bus.next_event {
                continue;
            }
            if bus.sleeping {
                clock = Self::sleep(bus, clock);
                continue;
            }
            bus.deadline = bus.working_limit(true);
            if bus.irq != 0 {
                if bus.uninterruptible_at == instruction_end {
                    // One more instruction.
                    bus.deadline = clock + 1;
                } else if !self.cpu.irq_off || bus.let_through_at == instruction_end {
                    clock = self.cpu.interrupt(bus, clock);
                    continue;
                }
            }
            let worked_until = self.cpu.run(bus, clock);
            clock = bus.after_work(worked_until, true);
            // No instruction came between.
            for at in [&mut bus.uninterruptible_at, &mut bus.let_through_at] {
                if *at == worked_until {
                    *at = clock;
                }
            }
        }
        self.clock = clock;
    }

    /// The processor sleeps: Suzy works, or nothing happens until the next event.
    fn sleep(bus: &mut Bus, clock: i64) -> i64 {
        if bus.irq != 0 {
            bus.sleeping = false;
            return clock;
        }
        bus.idle.dirty = true;
        let limit = bus.working_limit(false);
        let clock = bus
            .suzy
            .paint_sprites(&mut bus.ram, &mut bus.workbench, clock, limit);
        if !bus.suzy.engine.busy {
            bus.sleeping = false;
            bus.suzy_done = true;
        }
        bus.after_work(clock, false)
    }

    pub fn pixels(&self) -> &[u32] {
        self.screen.pixels()
    }

    pub fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.bus.synth.samples
    }

    /// All 64 KiB, at the addresses the programs use.
    pub fn work_ram(&mut self) -> &mut [u8] {
        let ram: &mut Ram = &mut self.bus.ram;
        &mut ram[..RAM_SIZE]
    }

    /// The EEPROM's content.
    pub fn battery_ram(&mut self) -> &mut [u8] {
        match &mut self.bus.eeprom {
            Some(chip) => &mut chip.cells,
            None => &mut [],
        }
    }
}

impl Bus {
    /// A place in the boot ROM that stands for one of its functions. `None` if there is no
    /// ROM here. Returns the time when it is done.
    pub(crate) fn boot_rom_call(&mut self, cpu: &mut Cpu, clock: i64) -> Option<i64> {
        /// Decrypting takes the real console much longer; nothing depends on it.
        const TIME: i64 = 16_000;
        if self.map & 0x04 != 0 {
            return None;
        }
        let target = match cpu.pc {
            boot::RESTART => {
                self.address = Default::default();
                boot::LOADER
            }
            boot::LOAD_NEXT => u16::from_le_bytes([self.ram[5], self.ram[6]]),
            _ => return None,
        };
        self.idle.dirty = true;
        let clock = clock + TIME;
        let at = |offset: usize| self.address.read_ahead(&self.rom_cartridge, offset as u16);
        let Some((code, length)) = boot::decrypt(at) else {
            // The console would show that something is wrong and stop.
            return Some(clock);
        };
        for (i, byte) in code.into_iter().enumerate() {
            self.ram[usize::from(target.wrapping_add(i as u16))] = byte;
        }
        self.address.count = self.address.count.wrapping_add(length as u16) & 0x7FF;
        cpu.pc = boot::LOADER;
        cpu.open = false;
        Some(clock)
    }
}
