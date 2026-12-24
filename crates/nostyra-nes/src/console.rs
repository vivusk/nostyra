//! The whole machine and its event-driven scheduler.
//!
//! The CPU runs undisturbed until the next event (vertical blank, an interrupt, a sound
//! sample to fetch, the end of the frame). Everything else is brought up to date at events
//! or when the CPU looks at it, never cycle by cycle.

use nostyra_cpu_6502::Cpu;

use crate::apu::Apu;
use crate::banks::{Banks, Sizes};
use crate::boards::{board, chr_ram_size, ram_sizes, sound_ram_copy, Board, Timer, MAX_RAM};
use crate::cartridge::{Cartridge, Region};
use crate::clock::Clocks;
use crate::controllers::Controllers;
use crate::dma::BREAK;
use crate::expansion_audio::Expansion;
use crate::idle_loop::IdleLoop;
use crate::memory_map::MemoryMap;
use crate::ppu::{Ppu, LINE, NMI_ON, PAGE};

pub(crate) const NMI: u16 = 0xFFFA;
const IRQ: u16 = 0xFFFE;

/// No NMI is waiting.
pub(crate) const NEVER: i32 = i32::MAX;

/// How far the sample channel's timer is from its first bit when the console is switched on.
/// That is up to chance; with this, sample fetches stop the CPU in the same cycles as in Mesen.
const SOUND_TIMER_PHASE: i32 = 319;

pub struct Console {
    pub(crate) cpu: Cpu,
    pub(crate) bus: Bus,
}

/// Everything but the processor.
pub struct Bus {
    pub(crate) map: MemoryMap,
    pub(crate) ppu: Ppu,
    pub(crate) apu: Apu,
    pub(crate) board: Box<dyn Board>,
    pub(crate) banks: Banks,
    pub(crate) expansion: Expansion,
    pub(crate) controllers: Controllers,
    pub(crate) region: Region,
    pub(crate) clocks: Clocks,
    pub(crate) timer: Timer,
    pub(crate) has_conflicts: bool,
    pub(crate) wants_ppu: bool,
    pub(crate) battery_size: usize,
    /// See `sound_ram_copy`.
    sound_ram: Option<usize>,
    /// The chip has got what was in the save file.
    pub(crate) sound_ram_loaded: bool,
    /// CPU clock (or, for boards that count rises, nothing) up to which the board counted.
    pub(crate) board_clock: i32,
    /// The processor's deadline, and its clock when it stopped there.
    pub(crate) next_event: i32,
    pub(crate) clock: i32,
    /// Bit 0: whether clock 0 is an odd cycle since power on.
    pub(crate) parity: i32,
    /// When the NMI line went down, until the CPU reacts.
    pub(crate) nmi_at: i32,
    /// The last instruction forbade IRQs, too late for one that was waiting.
    pub(crate) irq_let_through: bool,
    /// One more instruction runs before the next interrupt.
    pub(crate) one_more: bool,
    /// The opcode that runs while a fetch for the sound may stop the CPU.
    pub(crate) running: u8,
    /// The NMI of this frame's vertical blank is decided.
    pub(crate) vblank_seen: bool,
    /// Clock of the last write that only put back what was read before. If the next one is
    /// in the cycle after it, boards see two writes in a row.
    pub(crate) dummy_write_at: i32,
    pub(crate) idle: IdleLoop,
}

/// CPU clock rates.
pub fn cpu_hz(region: Region) -> f64 {
    match region {
        Region::Ntsc => 39_375_000.0 / 22.0,
        Region::Pal => 26_601_712.5 / 16.0,
        Region::Dendy => 26_601_712.5 / 15.0,
    }
}

impl Console {
    /// `None` if this core does not know the cartridge's board, or none has that much RAM.
    pub fn new(cart: &Cartridge<'_>) -> Option<Self> {
        let board = board(cart)?;
        let (battery, work) = ram_sizes(cart);
        if battery + work > MAX_RAM {
            return None;
        }
        let map = MemoryMap::new(cart.prg, battery, work);
        let chr_ram = chr_ram_size(cart);
        let banks = Banks::new(Sizes {
            prg_ram: map.ram_pages(),
            prg_rom: map.rom_pages(),
            chr_rom: cart.chr.len().div_ceil(PAGE) as u32,
            chr_ram: chr_ram.div_ceil(PAGE) as u32,
            mirroring: cart.mirroring,
        });
        let mut ppu = Ppu::new(cart.chr, chr_ram, cart.region);
        ppu.rises.watched = board.timer();
        let mut console = Self {
            cpu: Cpu::default(),
            bus: Bus {
                ppu,
                apu: Apu::new(cpu_hz(cart.region), cart.region == Region::Pal),
                timer: board.timer(),
                has_conflicts: board.has_conflicts(),
                wants_ppu: board.wants_ppu(),
                battery_size: 0,
                sound_ram: sound_ram_copy(cart),
                sound_ram_loaded: false,
                board,
                banks,
                map,
                expansion: Expansion::new(cart),
                controllers: Controllers::default(),
                region: cart.region,
                clocks: match cart.region {
                    Region::Ntsc => Clocks::new(3, 1),
                    Region::Pal => Clocks::new(16, 5),
                    Region::Dendy => Clocks::new(15, 5),
                },
                board_clock: 0,
                next_event: 0,
                clock: 0,
                parity: 0,
                nmi_at: NEVER,
                irq_let_through: false,
                one_more: false,
                running: 0,
                vblank_seen: false,
                dummy_write_at: NEVER,
                idle: IdleLoop::default(),
            },
        };
        console.bus.battery_size = console.bus.battery_ram().len();
        console.bus.show_banks();
        console.cpu.zero = 1;
        // The console starts where the PPU begins its first picture.
        console.bus.clock = console.bus.clocks.clock(console.bus.first_line());
        console.bus.sync_all(console.bus.clock);
        console.bus.vblank_seen = true;
        // Fetches first stop the CPU in a put cycle, so the timer runs in odd ones.
        console.bus.apu.dmc.next = (console.bus.clock + SOUND_TIMER_PHASE) | 1;
        if cart.region == Region::Pal {
            // How the two clocks lie to each other is up to chance; this is as in Mesen.
            *console.bus.clocks.origin() -= 4;
        }
        console.reset();
        Some(console)
    }

    /// The reset button: memory and the board's registers survive.
    pub fn reset(&mut self) {
        self.bus.sync_all(self.bus.clock);
        self.bus.ppu.reset();
        self.bus.apu.reset();
        self.bus.nmi_at = NEVER;
        self.bus.idle.dirty = true;
        let clock = self.bus.clock;
        self.bus.clock = self.cpu.reset(&mut self.bus, clock);
        self.bus.plan();
    }

    pub fn region(&self) -> Region {
        self.bus.region
    }

    /// Runs to the end of the picture. Without `render` it is not drawn.
    pub fn run_frame(&mut self, render: bool) {
        self.bus.ppu.render = render;
        self.bus.load_sound_ram();
        let end = self.bus.ppu.frame_dots;
        loop {
            self.handle_events();
            if self.bus.clocks.dot(self.bus.clock) >= end {
                break;
            }
            let clock = self.bus.clock;
            self.bus.clock = self.cpu.run(&mut self.bus, clock);
        }
        self.bus.finish_frame();
        self.bus.save_sound_ram();
    }

    /// What is due after an instruction: lost cycles, then interrupts.
    fn handle_events(&mut self) {
        let bus = &mut self.bus;
        // Cycles lost after the CPU looked for interrupts, in the last cycle but one.
        let late = bus.pay_for_sound(bus.running);
        let looked = bus.clock - late;
        bus.sync_events(looked);
        let one_more = std::mem::take(&mut bus.one_more);
        let let_through = !one_more && std::mem::take(&mut bus.irq_let_through);
        let interrupt = if one_more {
            None
        } else if bus.nmi_at < looked {
            bus.nmi_at = NEVER;
            Some(NMI)
        } else if (!self.cpu.irq_off || let_through) && bus.irq() {
            Some(IRQ)
        } else {
            None
        };
        let entered = interrupt.is_some_and(|vector| {
            let before = bus.clock;
            bus.clock = self.cpu.interrupt(bus, vector, before);
            // A stopped CPU does not answer.
            bus.clock != before
        });
        if entered {
            bus.idle.dirty = true;
            bus.one_more = false;
            bus.pay_for_sound(BREAK);
        }
        bus.watch_instruction(self.cpu.pc);
        bus.plan();
        if one_more {
            // Whatever is waiting comes after that one.
            bus.next_event = bus.clock + 1;
        } else if entered || late > 0 {
            bus.let_one_run(bus.clock);
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.bus.apu.synth.set_muted(muted);
    }

    pub fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.bus.apu.synth.samples
    }

    pub fn pixels(&self) -> &[u32] {
        &self.bus.ppu.pixels
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        self.bus.map.work_ram()
    }

    pub fn battery_ram(&mut self) -> &mut [u8] {
        self.bus.battery_ram()
    }

    /// Every RAM and its address. Of cartridge RAM, with a battery or without, only the
    /// first 8 KiB have one: the CPU sees no more at a time. RAM inside a chip has none,
    /// because it is not at 0x6000 (MMC6, X1-005) or not in the address space (EEPROMs).
    pub fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        add(0, self.bus.map.work_ram());
        add(0x6000, self.bus.map.first_ram_page());
    }

    /// See [`Controllers::hold`].
    pub fn hold_buttons(&mut self, pads: [u8; 4], four_players: bool) {
        self.bus.controllers.hold(pads, four_players);
    }
}

impl Bus {
    /// What the battery keeps.
    pub(crate) fn battery_ram(&mut self) -> &mut [u8] {
        match self.board.chip_ram() {
            Some(ram) => ram,
            None => self.map.battery_ram(),
        }
    }

    /// The frontend puts the save file into the battery's RAM before the first frame.
    fn load_sound_ram(&mut self) {
        if !self.sound_ram_loaded {
            self.sound_ram_loaded = true;
            if let (Some(start), Some(ram)) = (self.sound_ram, self.expansion.ram()) {
                ram.copy_from_slice(&self.map.battery_ram()[start..][..ram.len()]);
            }
        }
    }

    fn save_sound_ram(&mut self) {
        if let (Some(start), Some(ram)) = (self.sound_ram, self.expansion.ram()) {
            self.map.battery_ram()[start..][..ram.len()].copy_from_slice(ram);
        }
    }

    /// Whether anything pulls the IRQ line. Only as new as the last `sync_events`.
    #[inline(always)]
    pub(crate) fn irq(&self) -> bool {
        self.apu.irq() || self.timer != Timer::None && self.board.irq()
    }

    /// The dot at `clock`, also if this frame turns out to be a dot shorter just before.
    #[inline(always)]
    pub(crate) fn dot(&mut self, clock: i32) -> i32 {
        if self.ppu.may_shorten_before(self.clocks.dot(clock)) {
            self.sync_ppu(clock);
        }
        self.clocks.dot(clock)
    }

    /// Runs the PPU up to `clock`.
    #[inline(always)]
    pub(crate) fn sync_ppu(&mut self, clock: i32) {
        let dot = self.clocks.dot(clock).min(self.ppu.frame_dots);
        if self.ppu.advance(dot) {
            self.clocks.skip_dot();
            let dot = self.clocks.dot(clock).min(self.ppu.frame_dots);
            self.ppu.advance(dot);
        }
    }

    pub(crate) fn sync_apu(&mut self, clock: i32) {
        let map = &self.map;
        let read = |address| map.get(address).unwrap_or(0);
        self.apu.run(clock, &mut self.expansion, &read);
    }

    /// Lets the board count up to `clock`.
    #[inline(always)]
    pub(crate) fn sync_board(&mut self, clock: i32) {
        match self.timer {
            Timer::None => {}
            Timer::Cycles => {
                let cycles = clock - self.board_clock;
                if cycles > 0 {
                    self.board.count(cycles as u32);
                    self.board_clock = clock;
                }
            }
            Timer::Rises | Timer::Lines => {
                let dot = self.dot(clock).min(self.ppu.frame_dots);
                self.ppu.count_rises(dot);
                let rises = std::mem::take(&mut self.ppu.rises.count);
                if rises > 0 {
                    self.board.count(rises);
                }
            }
        }
    }

    pub(crate) fn sync_all(&mut self, clock: i32) {
        self.sync_ppu(clock);
        self.sync_apu(clock);
        self.sync_board(clock);
    }

    /// Whatever may have caused the event.
    pub(crate) fn sync_events(&mut self, clock: i32) {
        // The CPU looks for interrupts a cycle before the end of an instruction.
        if self.apu.next_event() < clock - 1 {
            self.sync_apu(clock - 1);
        }
        if self.timer != Timer::None {
            self.sync_board(clock);
        }
        let dot = self.clocks.dot(clock);
        self.see_vblank(clock - 1);
        if self.ppu.pos <= self.first_line() && dot > self.first_line() {
            self.sync_ppu(clock);
            self.idle.dirty = true;
        }
    }

    /// Decides whether the vertical blank causes an NMI, if it has begun at `clock`. In the
    /// cycle in which it begins the program can still take the interrupt back.
    #[inline(always)]
    pub(crate) fn see_vblank(&mut self, clock: i32) {
        if self.vblank_seen {
            return;
        }
        let nmi_at = self.clocks.clock(self.ppu.vblank_at);
        if nmi_at <= clock {
            self.sync_ppu(clock + 1);
            self.vblank_seen = true;
            self.idle.dirty = true;
            if self.ppu.vblank && self.ppu.control & NMI_ON != 0 {
                self.nmi_at = nmi_at;
            }
        }
    }

    /// Whatever happens, an instruction that starts at `clock` still runs.
    pub(crate) fn let_one_run(&mut self, clock: i32) {
        self.next_event = self.next_event.max(clock + 1);
    }

    /// The dot at which the picture begins.
    fn first_line(&self) -> i32 {
        self.ppu.pre_render + LINE
    }

    /// Finds the clock of the next event.
    pub(crate) fn plan(&mut self) {
        let mut next = self.clocks.clock(self.ppu.frame_dots);
        if !self.vblank_seen {
            next = next.min(self.clocks.clock(self.ppu.vblank_at) + 1);
        } else if self.ppu.pos <= self.first_line() {
            next = next.min(self.clocks.clock(self.first_line() + 1));
        }
        next = next.min(self.apu.next_event().saturating_add(2));
        next = next.min(self.sound_dma_event());
        if self.timer != Timer::None && !self.board.irq() {
            next = next.min(
                self.board_irq_at()
                    .saturating_add(1 + self.board.irq_delay()),
            );
        }
        self.next_event = next.min(self.nmi_at.saturating_add(1));
    }

    fn board_irq_at(&mut self) -> i32 {
        let Some(steps) = self.board.steps_to_irq() else {
            return NEVER;
        };
        match self.timer {
            Timer::Rises | Timer::Lines => match self.ppu.time_of_rise(steps) {
                Some(dot) => self.clocks.clock(dot),
                None => NEVER,
            },
            _ => self.board_clock.saturating_add_unsigned(steps),
        }
    }

    /// The board may count something else now.
    pub(crate) fn check_timer(&mut self, clock: i32) {
        let timer = self.board.timer();
        if timer != self.timer {
            self.sync_board(clock);
            self.ppu
                .count_rises(self.clocks.dot(clock).min(self.ppu.frame_dots));
            self.ppu.rises.restart(self.clocks.dot(clock));
            self.ppu.rises.watched = timer;
            self.timer = timer;
            self.board_clock = clock;
        }
    }

    /// Asks the board for its banks and shows them.
    pub(crate) fn show_banks(&mut self) {
        self.board.banks(&mut self.banks);
        self.map.install(&self.banks);
        if self.ppu.sees_other_banks(&self.banks) {
            self.ppu.install(&self.banks);
        }
    }

    fn finish_frame(&mut self) {
        self.sync_all(self.clock);
        let dots = self.ppu.frame_dots;
        self.ppu.finish_frame();
        if self.timer == Timer::Lines {
            self.board.picture_over();
        }
        let cycles = self.clocks.finish_frame(dots);
        self.clock -= cycles;
        self.board_clock = if self.timer == Timer::Cycles {
            self.board_clock - cycles
        } else {
            self.clock
        };
        if self.nmi_at != NEVER {
            self.nmi_at -= cycles;
        }
        self.parity ^= cycles & 1;
        self.apu.finish_frame(cycles);
        self.expansion.finish_frame(cycles);
        self.dummy_write_at = NEVER;
        self.vblank_seen = false;
        self.idle.dirty = true;
    }
}
