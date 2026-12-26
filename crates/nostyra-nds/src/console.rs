//! The machine: all parts, and what happens when.
//!
//! There is one time line, in cycles of the ARM9 (67.03 MHz). The processors take turns. A
//! turn ends at the next event, after [`TURN`] cycles, or when a processor tells the other
//! one something. While one sleeps, the other one's turn ends at the next event.

use nostyra_core_kit::state_fields;

use crate::card::Card;
use crate::code::Code;
use crate::cpu::{Cpu, IRQ};
use crate::dma::Dma;
use crate::gx::Gx;
use crate::interrupts::{line, Interrupts};
use crate::ipc::Ipc;
use crate::math_unit::MathUnit;
use crate::memory::{Memory, CODE, SIZE, TEXTURE};
use crate::radio::Radio;
use crate::raster::Raster;
use crate::rtc::Rtc;
use crate::screen::Screen;
use crate::screen_layers::Layers;
use crate::sound::Sound;
use crate::spi::Spi;
use crate::timers::Timers;
use crate::video::{Fifo, Video};
use crate::vram::{read_banks, Vram};
use crate::{bios, startup};

/// The most cycles one processor may run ahead of the other while both are awake. The one that
/// is ahead does not see what the other one writes to the shared memory in this time. After a
/// vertical blank the ARM9 of many games reads a counter there that the ARM7 has raised a few
/// hundred cycles before.
const TURN: u64 = 256;

/// The bit in which its addresses differ from those of other registers.
const RADIO: u32 = 0x80_0000;

pub const ARM9: usize = 0;
pub const ARM7: usize = 1;

/// A processor with what belongs to it alone.
pub struct Core {
    pub cpu: Cpu,
    pub code: Code,
    /// The address of the next instruction, while it does not run.
    pub pc: u32,
    /// How far it has come.
    pub clock: u64,
    /// It looks up from its work at the first jump from this time on.
    pub stop_at: u64,
    pub interrupts: Interrupts,
    /// Asleep until an interrupt.
    pub halted: bool,
    /// The geometry FIFO has no room for what it wrote.
    pub stalled: bool,
    /// `halted` or `stalled`.
    pub waits: bool,
}

impl Core {
    fn new() -> Self {
        Self {
            cpu: Cpu::default(),
            code: Code::new(),
            pc: 0,
            clock: 0,
            stop_at: 0,
            interrupts: Interrupts::default(),
            halted: false,
            stalled: false,
            waits: false,
        }
    }

    fn takes_interrupt(&self) -> bool {
        self.interrupts.master && self.interrupts.pending() && !self.cpu.irq_off
    }

    /// It cannot simply go on with the next instruction: it has to wait, an interrupt comes
    /// first, or other memory lies under the program.
    pub(crate) fn must_leave(&self) -> bool {
        self.waits || self.takes_interrupt() || self.code.has_left_page()
    }
}

state_fields!(Core: cpu, pc, clock, interrupts, halted, stalled);

pub struct Console {
    pub(crate) cores: [Core; 2],
    pub(crate) memory: Memory,
    pub(crate) vram: Vram,
    /// When the next event is due.
    pub(crate) next_event: u64,
    pub(crate) video: Video,
    pub(crate) dma: [Dma; 2],
    pub(crate) timers: [Timers; 2],
    pub(crate) ipc: Ipc,
    pub(crate) math: MathUnit,
    pub(crate) gx: Gx,
    pub(crate) raster: Raster,
    pub(crate) screens: [Screen; 2],
    /// Room to draw lines in.
    pub(crate) layers: Box<Layers>,
    pub(crate) fifo: Fifo,
    pub(crate) card: Card,
    pub(crate) spi: Spi,
    pub(crate) rtc: Rtc,
    pub(crate) sound: Sound,
    pub(crate) radio: Radio,
    /// Contents of the settings chip.
    pub(crate) settings: Vec<u8>,
    /// Pressed buttons as the hardware shows them: 0 for pressed. KEYINPUT and EXTKEYIN.
    pub(crate) keys: [u16; 2],
    /// KEYCNT.
    pub(crate) key_interrupt: [u16; 2],
    /// For the right stick, in 256ths of a pixel of the lower screen.
    pub(crate) cursor: Cursor,
    pub(crate) swap_was_pressed: bool,
    /// The user wants the lower screen on top.
    pub(crate) swaps_screens: bool,
    /// The frontend wants the upper screen on top at all times.
    pub(crate) never_swaps: bool,
    /// The user wants the console folded.
    pub(crate) is_closed: bool,
    /// EXMEMCNT, POWCNT1, POSTFLG and the like, which are only kept.
    pub(crate) kept: Kept,
    /// CP15.
    pub(crate) system: crate::cp15::System,
    pub(crate) rom: Vec<u8>,
    pub(crate) frame_done: bool,
    /// Somebody looks at the picture of this frame.
    pub(crate) is_visible: bool,
    /// Somebody listens to it.
    pub(crate) is_heard: bool,
    /// For the user.
    pub(crate) message: Option<String>,
    pub(crate) picture: Vec<u32>,
    pub(crate) audio: Vec<i16>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Cursor {
    pub x: i32,
    pub y: i32,
    /// Frames until it vanishes.
    pub shown: u8,
}

state_fields!(Cursor: x, y, shown);

impl Default for Cursor {
    fn default() -> Self {
        Self {
            x: 128 << 8,
            y: 96 << 8,
            shown: 0,
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Kept {
    pub external_memory: [u16; 2],
    /// POWCNT1 and POWCNT2.
    pub power: u32,
    pub power7: u32,
    pub post: [u8; 2],
    /// The whole machine stands still until an interrupt for the ARM7.
    pub asleep: bool,
}

state_fields!(Kept: external_memory, power, power7, post, asleep);

impl Console {
    /// Starts a game. The error is shown to the user.
    pub fn start(rom: &[u8]) -> Result<Self, String> {
        let header = startup::Header::read(rom)?;
        let mut console = Self {
            cores: [Core::new(), Core::new()],
            memory: Memory::new(),
            vram: Vram::default(),
            next_event: 0,
            video: Video::default(),
            dma: Default::default(),
            timers: Default::default(),
            ipc: Ipc::default(),
            math: MathUnit::default(),
            gx: Gx::new(),
            raster: Raster::new(),
            screens: Default::default(),
            layers: Box::new(Layers::new()),
            fifo: Fifo::new(),
            card: Card::new(rom),
            spi: Spi::new(),
            rtc: Rtc::new(),
            sound: Sound::default(),
            radio: Radio::default(),
            settings: crate::firmware::make(),
            keys: [0x3FF, 0x7F],
            key_interrupt: [0; 2],
            cursor: Cursor::default(),
            swap_was_pressed: false,
            swaps_screens: false,
            never_swaps: false,
            is_closed: false,
            kept: Kept::default(),
            system: Default::default(),
            rom: rom.to_vec(),
            frame_done: false,
            is_visible: true,
            is_heard: true,
            message: None,
            picture: vec![0; crate::video::WIDTH * crate::video::HEIGHT],
            audio: Vec::new(),
        };
        console.start_up(&header);
        Ok(console)
    }

    /// Runs until the screens have been drawn, or until the machine falls asleep.
    pub fn run_frame(&mut self) {
        self.frame_done = false;
        while !self.frame_done && !self.kept.asleep {
            let mut now = self.earlier_clock();
            while now < self.next_event && !self.kept.asleep {
                now = self.take_turns(now);
            }
            self.handle_events(now);
        }
    }

    /// Lets both processors run for a while, the ARM9 first. Gives the time both have
    /// reached.
    pub(crate) fn take_turns(&mut self, now: u64) -> u64 {
        if self.cores.iter().all(|core| core.waits) {
            for core in &mut self.cores {
                core.clock = core.clock.max(self.next_event);
            }
            return self.next_event;
        }
        for (side, other) in [(ARM9, ARM7), (ARM7, ARM9)] {
            if self.cores[other].waits {
                // Only this one or an event can wake it.
                self.run_side(side, self.next_event);
                let reached = self.cores[side].clock.min(self.next_event);
                let core = &mut self.cores[other];
                core.clock = core.clock.max(reached);
                return self.earlier_clock();
            }
        }
        self.run_side(ARM9, self.next_event.min(now + TURN));
        // It may have set up an event, or stopped early to be heard.
        let end = self.cores[ARM9].clock.min(self.next_event).max(now);
        self.run_side(ARM7, end);
        // The ARM7 may have stopped early, too: then it goes on first.
        self.earlier_clock()
    }

    pub(crate) fn earlier_clock(&self) -> u64 {
        self.cores[ARM9].clock.min(self.cores[ARM7].clock)
    }

    fn run_side(&mut self, side: usize, end: u64) {
        if side == ARM9 {
            self.run_until::<ARM9>(end);
        } else {
            self.run_until::<ARM7>(end);
        }
    }

    pub(crate) fn run_until<const SIDE: usize>(&mut self, end: u64) {
        let core = &mut self.cores[SIDE];
        if core.clock >= end {
            return;
        }
        if core.waits {
            core.clock = end;
            return;
        }
        core.stop_at = end;
        self.take_interrupt(SIDE);
        self.run::<SIDE>();
    }

    /// Something for `side` may have changed about interrupts.
    pub(crate) fn look_at_interrupts(&mut self, side: usize) {
        let core = &mut self.cores[side];
        if core.interrupts.pending() {
            let was_halted = core.halted;
            core.halted = false;
            core.waits = core.stalled;
            core.stop_at = 0;
            self.kept.asleep &= side != ARM7;
            if was_halted {
                // The other one may have a long turn, as this one slept.
                self.end_turn(side ^ 1);
            }
        }
    }

    pub(crate) fn request(&mut self, side: usize, interrupts: u32) {
        self.cores[side].interrupts.requests |= interrupts;
        self.look_at_interrupts(side);
    }

    fn take_interrupt(&mut self, side: usize) {
        let core = &mut self.cores[side];
        if core.takes_interrupt() {
            core.cpu.except(IRQ, core.pc.wrapping_add(4));
            core.pc = bios::vectors(side) + 0x18;
        }
    }

    /// The processor sleeps until an interrupt comes.
    pub(crate) fn halt(&mut self, side: usize) {
        if !self.cores[side].interrupts.pending() {
            self.cores[side].halted = true;
            self.cores[side].waits = true;
        }
    }

    /// The ARM7 chooses how to save power.
    pub(crate) fn power_down(&mut self, mode: u32) {
        match mode {
            2 => self.halt(ARM7),
            3 => self.sleep(),
            _ => {}
        }
    }

    /// Everything stands still until an interrupt for the ARM7: usually the one that comes
    /// when somebody unfolds the console.
    pub(crate) fn sleep(&mut self) {
        self.halt(ARM7);
        self.kept.asleep = self.cores[ARM7].halted;
    }

    /// An event comes earlier than expected.
    pub(crate) fn expect(&mut self, side: usize, due: u64) {
        if due < self.next_event {
            self.next_event = due;
            let core = &mut self.cores[side];
            core.stop_at = core.stop_at.min(due);
        }
    }

    /// The other processor should hear of this soon.
    pub(crate) fn end_turn(&mut self, side: usize) {
        self.cores[side].stop_at = 0;
    }

    pub(crate) fn handle_events(&mut self, now: u64) {
        if self.video.due <= now {
            self.video_event();
        }
        for side in 0..2 {
            if self.timers[side].due <= now {
                let interrupts = self.timers[side].overflow(now);
                self.request(side, interrupts);
            }
        }
        if self.card.bus.due <= now {
            self.card_event(now);
        }
        if self.gx.due <= now {
            self.attend_gx(now);
        }
        if self.radio.due <= now {
            self.radio_event();
        }
        self.next_event = self
            .video
            .due
            .min(self.timers[0].due)
            .min(self.timers[1].due)
            .min(self.card.bus.due)
            .min(self.gx.due)
            .min(self.radio.due);
    }

    /// The geometry engine has worked off enough for somebody who waits.
    pub(crate) fn attend_gx(&mut self, now: u64) {
        self.gx.catch_up(now);
        self.feed_gx(now);
        if self.cores[ARM9].stalled && self.gx.has_room() && !self.gx_holds_transfer() {
            let core = &mut self.cores[ARM9];
            core.stalled = false;
            core.waits = core.halted;
        }
        if self.gx.wants_interrupt() {
            self.request(ARM9, line::GEOMETRY);
        }
        let waits = self.cores[ARM9].stalled || self.gx_is_fed();
        self.gx.plan(now, waits);
    }

    /// Anything but plain unmarked memory. Gives the bytes and the additional time.
    #[inline(never)]
    pub(crate) fn load_slowly<const SIDE: usize, const N: usize>(
        &mut self,
        address: u32,
        now: u64,
    ) -> ([u8; N], u64) {
        let aligned = address & !3;
        let (value, wait) = match address >> 24 {
            4 if SIDE == ARM7 && address & RADIO != 0 => (self.read_radio(address, N, now), 8),
            4 => (
                self.read_io(SIDE, aligned, now),
                if SIDE == ARM9 { 7 } else { 0 },
            ),
            6 => {
                let banks = self.vram.banks_at(SIDE, address);
                let low = read_banks(&self.memory, banks, aligned);
                let high = read_banks(&self.memory, banks, aligned | 2);
                (u32::from(low) | u32::from(high) << 16, 7)
            }
            // The slot for older cartridges is empty: nothing drives the bus.
            8..=0xA if (self.kept.external_memory[ARM9] >> 7 & 1 != 0) == (SIDE == ARM7) => {
                (u32::MAX, 20)
            }
            _ => (0, 7),
        };
        let bytes = (value >> (8 * (address & 3 & !(N as u32 - 1)))).to_le_bytes();
        (std::array::from_fn(|i| bytes[i & 3]), wait)
    }

    #[inline(never)]
    pub(crate) fn store_slowly<const SIDE: usize, const N: usize>(
        &mut self,
        address: u32,
        value: [u8; N],
        now: u64,
    ) -> u64 {
        if let Some((place, wait)) = self.memory.write_place::<N>(SIDE, address) {
            self.memory.set(place, value);
            self.changed(place, N);
            return wait;
        }
        let shift = 8 * (address & 3 & !(N as u32 - 1));
        let wide = u32::from_le_bytes(std::array::from_fn(|i| value.get(i).map_or(0, |&b| b)));
        match address >> 24 {
            4 if SIDE == ARM7 && address & RADIO != 0 => {
                self.write_radio(address, &value, now);
                8
            }
            4 => {
                let mask = (u32::MAX >> (32 - 8 * N as u32)) << shift;
                self.write_io(SIDE, address & !3, wide << shift, mask, now);
                if SIDE == ARM9 {
                    7
                } else {
                    0
                }
            }
            6 if N > 1 || SIDE == ARM7 => {
                let mut banks = self.vram.banks_at(SIDE, address);
                while banks != 0 {
                    let bank = banks.trailing_zeros() as usize;
                    let place = Vram::place(bank, address & !(N as u32 - 1));
                    self.memory.set(place, value);
                    self.changed(place, N);
                    banks &= banks - 1;
                }
                self.cores[SIDE]
                    .code
                    .forget_elsewhere(address & !(N as u32 - 1), N);
                7
            }
            _ => 7,
        }
    }

    /// Something was written to memory that may be marked.
    #[inline(always)]
    pub(crate) fn changed(&mut self, place: usize, size: usize) {
        let mark = self.memory.marks[(place & (SIZE - 1)) >> crate::memory::MARK_BITS];
        if mark != 0 {
            self.forget(mark, place, size);
        }
    }

    fn forget(&mut self, mark: u8, place: usize, size: usize) {
        for (core, code) in self.cores.iter_mut().zip(CODE) {
            if mark & code != 0 {
                core.code.forget(place, size);
            }
        }
        if mark & TEXTURE != 0 {
            self.raster.textures.changed(&mut self.memory, place);
        }
    }

    #[inline(always)]
    pub(crate) fn load_any<const SIDE: usize, const N: usize>(
        &mut self,
        address: u32,
        now: u64,
    ) -> ([u8; N], u64) {
        match self.memory.load::<SIDE, N>(address) {
            Some(loaded) => loaded,
            None => self.load_slowly::<SIDE, N>(address, now),
        }
    }

    #[inline(always)]
    pub(crate) fn store_any<const SIDE: usize, const N: usize>(
        &mut self,
        address: u32,
        value: [u8; N],
        now: u64,
    ) -> u64 {
        match self.memory.store::<SIDE, N>(address, value) {
            Some(wait) => wait,
            None => self.store_slowly::<SIDE, N>(address, value, now),
        }
    }
}
