//! The whole machine.

use nostyra_core_kit::state_fields;

use crate::backup::{Backup, Kind};
use crate::cartridge::Cartridge;
use crate::code::{Code, Fetch};
use crate::cpu::{Cpu, Time, IRQ};
use crate::dma::Dma;
use crate::idle_loop::Waiting;
use crate::memory::{regions, Region, EWRAM, IWRAM, ROM, VRAM};
use crate::ppu::Ppu;
use crate::rtc::Gpio;
use crate::serial::Serial;
use crate::sound::Sound;
use crate::timer::Timers;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 160;
pub const CLOCK_RATE: u32 = 1 << 24;

/// The clock when a console is switched on. Not zero, so that times a little before the
/// present are still positive.
pub const POWER_ON: u64 = 0x10_0000;

pub const IRQ_VBLANK: u16 = 1;
pub const IRQ_HBLANK: u16 = 2;
pub const IRQ_VCOUNT: u16 = 4;
/// Of the first one; three more follow.
pub const IRQ_TIMER: u16 = 8;
pub const IRQ_SERIAL: u16 = 0x80;
pub const IRQ_DMA: u16 = 0x100;
pub const IRQ_KEYPAD: u16 = 0x1000;

/// Clocks from a request until the processor notices.
const IRQ_DELAY: u64 = 3;

#[derive(Default)]
pub struct Interrupts {
    pub enabled: u16,
    pub flags: u16,
    pub master: bool,
    /// When the processor can notice; only valid while there is a request.
    seen_at: u64,
    has_request: bool,
}

state_fields!(Interrupts: enabled, flags, master, seen_at, has_request);

impl Interrupts {
    /// For times from a damaged file.
    pub fn repair(&mut self, clock: u64) {
        self.seen_at = self.seen_at.min(clock + IRQ_DELAY);
        self.has_request = self.enabled & self.flags != 0;
    }
}

pub struct Console {
    pub(crate) cpu: Cpu,
    /// Place of the next instruction in `code.ops`.
    pub(crate) at: u32,
    pub(crate) time: Time,
    /// The processor stops here. Zero: as soon as possible.
    pub(crate) next_event: u64,
    pub(crate) fetch: Fetch,
    pub(crate) regions: Box<[Region; 256]>,
    /// See `memory` for the order.
    pub(crate) memory: Vec<u8>,
    pub(crate) code: Code,
    pub(crate) rom_size: u32,
    pub(crate) wait_control: u16,
    /// What programs see when they read the BIOS: its opcode fetched last.
    pub(crate) bios_latch: u32,
    pub(crate) halted: bool,
    pub(crate) irq: Interrupts,
    pub(crate) keys: u16,
    pub(crate) key_control: u16,
    pub(crate) post_flag: u8,
    pub(crate) timers: Timers,
    /// When the timers next have to be looked at. Zero: not worked out yet.
    pub(crate) timers_due: u64,
    pub(crate) dma: Dma,
    pub(crate) ppu: Ppu,
    pub(crate) sound: Sound,
    pub(crate) serial: Serial,
    pub(crate) backup: Backup,
    pub(crate) gpio: Gpio,
    pub(crate) waiting: Waiting,
    pub(crate) frame_done: bool,
}

impl Console {
    pub fn new(cartridge: &Cartridge) -> Self {
        let mut memory = vec![0; ROM];
        memory.extend_from_slice(&cartridge.rom);
        let mut console = Self {
            cpu: Cpu::default(),
            at: 0,
            time: Time::default(),
            next_event: 0,
            fetch: Fetch::default(),
            regions: regions(cartridge.backup == Kind::Eeprom),
            memory,
            code: Code::new(),
            rom_size: cartridge.rom.len() as u32,
            wait_control: 0,
            bios_latch: 0,
            halted: false,
            irq: Interrupts::default(),
            keys: 0,
            key_control: 0,
            post_flag: 0,
            timers: Timers::default(),
            timers_due: 0,
            dma: Dma::default(),
            ppu: Ppu::new(),
            sound: Sound::new(POWER_ON),
            serial: Serial::default(),
            backup: Backup::new(cartridge.backup),
            gpio: Gpio::new(cartridge.has_clock),
            waiting: Waiting::new(),
            frame_done: false,
        };
        console.start_up(POWER_ON);
        console
    }

    /// The reset button: the cartridge's memory and clock stay.
    pub fn reset(&mut self) {
        self.reset_at(POWER_ON);
    }

    /// The same, but the clock goes on from a time of its own.
    pub(crate) fn reset_at(&mut self, clock: u64) {
        self.memory[..ROM].fill(0);
        self.code.clear();
        self.cpu = Cpu::default();
        self.time = Time::default();
        (self.wait_control, self.halted, self.key_control) = (0, false, 0);
        self.irq = Interrupts::default();
        self.timers = Timers::default();
        self.timers_due = 0;
        self.dma = Dma::default();
        self.ppu.reset();
        self.sound.reset(clock);
        self.serial = Serial::default();
        self.backup.reset();
        self.gpio.reset();
        self.waiting.forget();
        self.start_up(clock);
    }

    /// Runs one frame; it ends when the last line is out. Bits of `keys`: A, B, Select,
    /// Start, right, left, up, down, R, L. Without `render` the picture is not drawn.
    pub fn run_frame(&mut self, keys: u16, render: bool) {
        self.ppu.start_frame(render);
        self.set_keys(keys);
        self.frame_done = false;
        self.next_event = 0;
        while !self.frame_done {
            self.step();
        }
        self.run_timers(self.time.clock);
        self.sound.finish(self.time.clock);
    }

    /// Runs up to the next event, or handles one.
    pub(crate) fn step(&mut self) {
        if self.time.clock >= self.next_event {
            self.run_events();
            if self.frame_done {
                return;
            }
        }
        if self.dma.is_due(self.time.clock) {
            self.run_dma();
        } else if self.halted {
            self.time.clock = self.time.clock.max(self.next_event);
            self.time.ready = self.time.ready.max(self.time.clock);
        } else if self.is_interrupted() {
            self.interrupt();
        } else {
            self.waiting.forget();
            self.run_cpu();
        }
    }

    /// Everything that happens by itself up to the present.
    fn run_events(&mut self) {
        let clock = self.time.clock;
        if clock >= self.timers_due {
            self.run_timers(clock);
            self.timers_due = 0;
        }
        if clock >= self.ppu.next_event() {
            self.run_video_events(clock);
        }
        if self.serial.is_done(clock) {
            self.request(IRQ_SERIAL, clock);
        }
        if self.halted && self.irq.has_request && self.irq.seen_at <= clock {
            self.halted = false;
        }
        self.reschedule();
    }

    pub(crate) fn reschedule(&mut self) {
        let clock = self.time.clock;
        if self.timers_due == 0 {
            self.timers_due = self.timers.next_event(&self.sound, &self.dma);
        }
        let mut next = self
            .ppu
            .next_event()
            .min(self.timers_due)
            .min(self.serial.done_at)
            .min(self.dma.next_start(clock));
        let wanted = self.halted || self.irq.master && !self.cpu.irq_off;
        if self.irq.has_request && wanted {
            next = next.min(self.irq.seen_at);
        }
        // What is due already is not waited for again.
        self.next_event = next.max(clock + 1);
    }

    /// Stops the processor after this instruction: something changed that events or the
    /// main loop depend on.
    #[inline(always)]
    pub(crate) fn attention(&mut self) {
        self.next_event = 0;
    }

    /// The timers, or what waits for their overflows, changed.
    pub(crate) fn timers_changed(&mut self) {
        self.timers_due = 0;
        self.attention();
    }

    pub(crate) fn request(&mut self, interrupt: u16, clock: u64) {
        self.irq.flags |= interrupt;
        self.update_interrupts(clock);
    }

    pub(crate) fn update_interrupts(&mut self, clock: u64) {
        let has_request = self.irq.enabled & self.irq.flags != 0;
        if has_request && !self.irq.has_request {
            self.irq.seen_at = clock + IRQ_DELAY;
        }
        self.irq.has_request = has_request;
        self.attention();
    }

    fn is_interrupted(&self) -> bool {
        self.irq.has_request
            && self.irq.master
            && !self.cpu.irq_off
            && self.irq.seen_at <= self.time.clock
    }

    fn interrupt(&mut self) {
        // As if a branch with link had come in between.
        let from = self.pc().wrapping_add(4);
        let mut time = self.time;
        time.clock = (time.clock + self.fetch.base).max(time.ready);
        self.cpu.except(IRQ, from);
        self.choose_fetch();
        self.time = self.jump(0x18, time);
    }

    fn set_keys(&mut self, keys: u16) {
        self.keys = keys & 0x3FF;
        self.check_keys();
    }

    /// The keypad interrupt: any of the chosen keys, or all of them.
    pub(crate) fn check_keys(&mut self) {
        let chosen = self.key_control & 0x3FF;
        let pressed = self.keys & chosen;
        let holds = if self.key_control >> 15 != 0 {
            pressed == chosen
        } else {
            pressed != 0
        };
        if self.key_control >> 14 & 1 != 0 && holds {
            self.request(IRQ_KEYPAD, self.time.clock);
        }
    }

    pub fn picture(&self) -> &[u32] {
        self.ppu.picture()
    }

    /// Interleaved stereo samples; the caller empties the buffer.
    pub fn audio(&mut self) -> &mut Vec<i16> {
        self.sound.samples()
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.sound.set_muted(muted);
    }

    /// Internal work RAM, and the external one right behind it.
    pub fn work_ram(&mut self) -> &mut [u8] {
        &mut self.memory[IWRAM..VRAM]
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        self.backup.memory()
    }

    /// Every RAM and its address. The cartridge's memory is shown from 0xE000000 on, also an
    /// EEPROM, which games reach in another way; of 128 KiB flash only the first bank.
    pub fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        let (internal, external) = self.work_ram().split_at_mut(EWRAM - IWRAM);
        add(0x300_0000, internal);
        add(0x200_0000, external);
        let saved = self.battery_ram();
        let shown = saved.len().min(0x1_0000);
        add(0xE00_0000, &mut saved[..shown]);
    }

    pub fn has_clock(&self) -> bool {
        self.gpio.has_clock
    }

    /// Local time in seconds since 1970 for the cartridge's clock, if it is known.
    pub fn set_time(&mut self, now: Option<i64>) {
        self.gpio.clock.set_time(now);
    }
}
