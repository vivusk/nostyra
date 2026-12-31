//! The machine: all units, the clock and the events that connect them.

use std::time::Instant;

use nostyra_core_kit::{Input, Outputs};

use crate::ai::Ai;
use crate::boot_chip::BootChip;
use crate::cartridge::Cartridge;
use crate::code::{Caches, Code};
use crate::cpu::{cop0, exception, status, Cpu};
use crate::memory::Ram;
use crate::paks::Plugged;
use crate::pi::Pi;
use crate::profile::{Profile, Unit};
use crate::rdp::Rdp;
use crate::rsp::Rsp;
use crate::run::Way;
use crate::saves::Saves;
use crate::si::{Controller, Si};
use crate::vi::Vi;

/// Cycles of the CPU per second. All times are in these cycles.
pub const CPU_CLOCK: u64 = 93_750_000;

/// How far the RSP may be behind the CPU, in cycles.
const RSP_SLICE: u64 = 1500;

/// Interrupts of the RCP, as bits of MI_INTERRUPT.
pub mod interrupt {
    pub const SP: u32 = 1;
    pub const SI: u32 = 1 << 1;
    pub const AI: u32 = 1 << 2;
    pub const VI: u32 = 1 << 3;
    pub const PI: u32 = 1 << 4;
    pub const DP: u32 = 1 << 5;
}

/// Things that happen at a known time.
#[derive(Clone, Copy)]
pub enum Event {
    /// The end of a picture.
    Field,
    ViLine,
    Compare,
    Pi,
    Si,
    Ai,
    Rsp,
    Dp,
}
const EVENTS: usize = 8;
pub const NEVER: u64 = u64::MAX;

pub struct Console {
    pub cpu: Cpu,
    pub ram: Ram,
    pub code: Code,
    pub caches: Caches,
    pub rsp: Rsp,
    pub rdp: Rdp,
    pub vi: Vi,
    pub ai: Ai,
    pub pi: Pi,
    pub si: Si,
    pub cartridge: Cartridge,
    pub saves: Saves,
    pub mi_interrupts: u32,
    pub mi_mask: u32,
    pub ri: [u32; 8],
    pub clock: u64,
    /// The CPU stops here at the latest to look at events and interrupts.
    pub next_event: u64,
    pub times: [u64; EVENTS],
    /// Where the clock was when Count was 0, in cycles.
    pub(crate) count_base: u64,
    pub field_is_over: bool,
    pub outputs: Outputs,
    pub profile: Profile,
    /// Only while a block runs.
    pub(crate) way: Way,
}

impl Console {
    /// `None` if the file is no game.
    pub fn new(rom: &[u8]) -> Option<Self> {
        let mut console = Self {
            cpu: Cpu::new(),
            ram: Ram::new(),
            code: Code::new(),
            caches: Caches::new(),
            rsp: Rsp::new(),
            rdp: Rdp::new(),
            vi: Vi::new(),
            ai: Ai::new(),
            pi: Pi::default(),
            si: Si::new(),
            cartridge: Cartridge::new(rom)?,
            saves: Saves::new(),
            mi_interrupts: 0,
            mi_mask: 0,
            ri: [0; 8],
            way: Way::default(),
            clock: 0,
            next_event: 0,
            times: [NEVER; EVENTS],
            count_base: 0,
            field_is_over: false,
            outputs: Outputs {
                video: true,
                audio: true,
            },
            profile: Profile::default(),
        };
        console.si.paks.first = Plugged::for_game(console.cartridge.code);
        console.start_up();
        Some(console)
    }

    /// Does what the boot code in the PIF does: checks nothing, and starts the loader that
    /// each game brings along.
    fn start_up(&mut self) {
        let head = self.cartridge.head();
        self.rsp.core.dmem.copy_from_slice(&head);
        if self.cartridge.boot_chip() == BootChip::Cic6105 {
            self.rsp.leave_as_6105();
        }
        let r = &mut self.cpu.r;
        r[11] = 0xFFFF_FFFF_A400_0040;
        r[20] = u64::from(!self.cartridge.is_pal);
        r[22] = self.cartridge.boot_chip().seed().into();
        r[29] = 0xFFFF_FFFF_A400_1FF0;
        r[31] = 0xFFFF_FFFF_A400_1550;
        self.cpu.pc = 0xA400_0040;
        // Memory is ready for use: the loader leaves its set-up out, and with it the search
        // for how much there is.
        self.ri[3] = 0x14;
        self.before_write(0x318);
        self.ram.write32(0x318, crate::memory::RAM as u32);
        self.ram.write32(0x3F0, crate::memory::RAM as u32);
        self.start_field();
    }

    /// The button on the front, near enough.
    pub fn restart(&mut self) {
        self.cpu = Cpu::new();
        self.rsp = Rsp::new();
        self.recall_drawing();
        self.rdp.restart();
        self.vi = Vi::new();
        self.ai = Ai::new();
        self.pi = Pi::default();
        let plugged = self.si.paks.first;
        self.si = Si::new();
        self.si.paks.first = plugged;
        self.saves.restart();
        self.code.forget_all(&mut self.ram);
        self.code.set_full_fpu(true, &mut self.ram);
        self.mi_interrupts = 0;
        self.mi_mask = 0;
        self.times = [NEVER; EVENTS];
        self.start_up();
    }

    pub fn run_frame(&mut self, input: &Input, outputs: Outputs) {
        // WebAssembly has no clock, but no threads either.
        let start = self.draws_on_a_thread().then(Instant::now);
        self.outputs = outputs;
        self.si.controllers = std::array::from_fn(|port| {
            (input.devices[port] != 0)
                .then(|| Controller::from_input(input.pads[port], input.sticks[port]))
        });
        self.field_is_over = false;
        if outputs.audio {
            self.start_to_hear();
        }
        while !self.field_is_over {
            self.handle_events();
            self.profile.enter(Unit::Cpu);
            self.run_cpu();
            self.profile.leave();
        }
        if outputs.audio {
            self.stop_to_hear();
        }
        if outputs.video {
            self.profile.enter(Unit::Video);
            self.draw_screen();
            self.profile.leave();
        }
        if let Some(start) = start {
            self.choose_who_draws(start);
        }
    }

    pub fn schedule(&mut self, event: Event, time: u64) {
        self.times[event as usize] = time;
        self.next_event = self.next_event.min(time);
    }

    fn take(&mut self, event: Event) -> bool {
        let time = &mut self.times[event as usize];
        let due = *time <= self.clock;
        if due {
            *time = NEVER;
        }
        due
    }

    pub(crate) fn handle_events(&mut self) {
        // A task of the RSP that ends with the picture must be seen to end before the RDP does:
        // games wait for the two in that order.
        let drawn = self.times[Event::Dp as usize] <= self.clock;
        if self.take(Event::Rsp) || drawn {
            self.run_rsp(self.clock);
        }
        if self.take(Event::Dp) {
            self.interrupt(interrupt::DP);
        }
        if self.take(Event::Pi) {
            self.pi.busy = false;
            self.interrupt(interrupt::PI);
        }
        if self.take(Event::Si) {
            self.finish_si();
        }
        if self.take(Event::Ai) {
            self.finish_ai();
        }
        if self.take(Event::ViLine) {
            self.interrupt(interrupt::VI);
        }
        if self.take(Event::Field) {
            self.field_is_over = true;
            self.start_field();
            self.go_on_drawing();
        }
        if self.take(Event::Compare) {
            self.cpu.cop0[cop0::CAUSE] |= 0x8000;
            self.schedule(Event::Compare, self.clock + (2 << 32));
        }
        self.next_event = self.times.iter().copied().min().unwrap_or(NEVER);
        if self.field_is_over {
            self.next_event = 0;
        }
        if self.cpu.status() & (status::IE | status::EXL | status::ERL) == status::IE
            && self.wants_interrupt()
        {
            let next = self.next_event;
            self.raise(exception::INTERRUPT, self.cpu.pc, false);
            self.next_event = next;
        }
    }

    pub fn interrupt(&mut self, bits: u32) {
        self.mi_interrupts |= bits;
        self.next_event = 0;
    }

    /// The line from the RCP to the CPU, as a bit of Cause.
    pub(crate) fn interrupt_lines(&self) -> u32 {
        if self.mi_interrupts & self.mi_mask != 0 {
            0x400
        } else {
            0
        }
    }

    /// Count runs at half the clock.
    pub(crate) fn count_at(&self, now: u64) -> u64 {
        now.wrapping_sub(self.count_base) >> 1
    }

    pub(crate) fn set_count(&mut self, value: u32, now: u64) {
        self.count_base = now.wrapping_sub(u64::from(value) << 1);
        self.set_compare(self.cpu.cop0[cop0::COMPARE] as u32, now);
    }

    pub(crate) fn set_compare(&mut self, value: u32, now: u64) {
        let left = value.wrapping_sub(self.count_at(now) as u32);
        let left = if left == 0 { 1 << 32 } else { u64::from(left) };
        self.schedule(Event::Compare, now + left * 2);
    }

    /// Lets the RSP catch up with the CPU.
    pub(crate) fn run_rsp(&mut self, now: u64) {
        if self.rsp.is_halted() {
            return;
        }
        self.profile.enter(Unit::Rsp);
        self.run_rsp_until(now);
        self.profile.leave();
        if !self.rsp.is_halted() {
            self.schedule(Event::Rsp, now + RSP_SLICE);
        }
    }
}
