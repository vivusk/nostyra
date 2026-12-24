//! Everything the processor reaches: memory, the two custom chips and the cartridge, and
//! when what happens.
//!
//! Times are in ticks of the 16 MHz clock. The chips are brought up to date only when the
//! processor accesses them or when something they do matters: `next_event`.

use nostyra_core_kit::state_fields;

use crate::boot;
use crate::cartridge::{Address, Rom};
use crate::eeprom::Eeprom;
use crate::idle_loop::IdleLoop;
use crate::sound::Sound;
use crate::sprite::Workbench;
use crate::suzy::Suzy;
use crate::synth::Synth;
use crate::thief::Thief;
use crate::timers::{Timers, BAUD, SOUND};
use crate::uart::Uart;
use crate::video::Video;

pub const CLOCK_RATE: u32 = 16_000_000;

pub const RAM_SIZE: usize = 0x1_0000;
/// Three more bytes let instructions be read as a whole.
pub type Ram = [u8; RAM_SIZE + 4];

/// From here on other things than memory can be in the way.
pub const HIGH: u16 = 0xFC00;

/// The serial port's interrupt.
const UART_INTERRUPT: u8 = 1 << BAUD;

/// Bits of MAPCTL.
const SUZY_OFF: u8 = 0x01;
const MIKEY_OFF: u8 = 0x02;
const ROM_OFF: u8 = 0x04;
const VECTORS_OFF: u8 = 0x08;
const NO_PAGE_MODE: u8 = 0x80;

pub struct Bus {
    pub ram: Box<Ram>,
    rom: [u8; boot::ROM_SIZE],
    pub map: u8,
    /// Whether reading a program byte after byte saves a tick each.
    pub paged: bool,

    pub timers: Timers,
    pub sound: Sound,
    pub video: Video,
    pub uart: Uart,
    pub irq: u8,
    pub suzy: Suzy,
    /// Suzy finished and this was not acknowledged: the processor cannot sleep.
    pub suzy_done: bool,
    pub sleeping: bool,
    /// Mikey's port: directions, data and the audio input's comparator.
    pub port_direction: u8,
    pub port: u8,

    pub rom_cartridge: Rom,
    pub address: Address,
    pub eeprom: Option<Eeprom>,

    /// Held buttons: JOYSTICK and SWITCHES.
    pub buttons: [u8; 2],

    pub thief: Thief,
    /// The processor stops after the instruction that reaches this time.
    pub deadline: i64,
    /// Neither events nor the end of the frame come before this.
    pub next_event: i64,
    pub frame_end: i64,
    /// An instruction that ended then must be followed by another one before an interrupt.
    pub uninterruptible_at: i64,
    /// Interrupts were forbidden by the instruction that ended then: too late for one that
    /// was already waiting.
    pub let_through_at: i64,

    pub synth: Synth,
    pub workbench: Box<Workbench>,
    pub idle: IdleLoop,
}

state_fields!(Bus: map, timers, sound, video, uart, irq, suzy, suzy_done, sleeping, port_direction, port, address, thief, uninterruptible_at, let_through_at);

fn no_ram() -> Box<Ram> {
    // Without a detour over the stack.
    let ram = vec![0; RAM_SIZE + 4].into_boxed_slice();
    ram.try_into()
        .unwrap_or_else(|_| Box::new([0; RAM_SIZE + 4]))
}

impl Bus {
    pub fn new(rom_cartridge: Rom, eeprom: Option<Eeprom>) -> Self {
        Self {
            ram: no_ram(),
            rom: boot::rom(),
            map: 0,
            paged: true,
            timers: Timers::default(),
            sound: Sound::default(),
            video: Video::new(),
            uart: Uart::default(),
            irq: 0,
            suzy: Suzy::default(),
            suzy_done: false,
            sleeping: false,
            port_direction: 0,
            port: 0,
            rom_cartridge,
            address: Address::default(),
            eeprom,
            buttons: [0; 2],
            thief: Thief::default(),
            deadline: 0,
            next_event: 0,
            frame_end: 0,
            uninterruptible_at: -1,
            let_through_at: -1,
            synth: Synth::new(),
            workbench: Box::new(Workbench::new()),
            idle: IdleLoop::default(),
        }
    }

    // --- What the processor uses -----------------------------------------------------------

    /// The bytes at `pc`: the opcode is the lowest one.
    #[inline(always)]
    pub fn code(&self, pc: u16) -> u32 {
        let at = usize::from(pc);
        if pc < HIGH - 2 {
            u32::from_le_bytes([
                self.ram[at],
                self.ram[at + 1],
                self.ram[at + 2],
                self.ram[at + 3],
            ])
        } else {
            self.high_code(pc)
        }
    }

    #[cold]
    #[inline(never)]
    fn high_code(&self, pc: u16) -> u32 {
        (0..3).fold(0, |code, i| {
            code | u32::from(self.peek(pc.wrapping_add(i))) << (8 * i)
        })
    }

    /// The byte that a program finds at an address. The chips' registers do not hold any.
    fn peek(&self, address: u16) -> u8 {
        let hidden = match address >> 8 {
            0xFC => self.map & SUZY_OFF == 0,
            0xFD => self.map & MIKEY_OFF == 0,
            _ => false,
        };
        if hidden {
            0xFF
        } else if self.shows_rom(address) {
            self.rom[usize::from(address - boot::ROM)]
        } else {
            self.ram[usize::from(address)]
        }
    }

    fn shows_rom(&self, address: u16) -> bool {
        match address {
            0xFE00..=0xFFF7 => self.map & ROM_OFF == 0,
            0xFFFA..=0xFFFF => self.map & VECTORS_OFF == 0,
            _ => false,
        }
    }

    /// Reads a byte; the access begins at `clock`. Returns the time of its end as well.
    #[inline(always)]
    pub fn read(&mut self, address: u16, clock: i64) -> (u8, i64) {
        if address < HIGH {
            (self.ram[usize::from(address)], clock + crate::cpu::CYCLE)
        } else {
            self.read_high(address, clock)
        }
    }

    #[inline(never)]
    fn read_high(&mut self, address: u16, clock: i64) -> (u8, i64) {
        match address {
            0xFC00..=0xFCFF if self.map & SUZY_OFF == 0 => self.read_suzy(address as u8, clock),
            0xFD00..=0xFDFF if self.map & MIKEY_OFF == 0 => self.read_mikey(address as u8, clock),
            // The unused bits are 1; bit 7 comes back inverted.
            0xFFF9 => ((self.map | 0x70) ^ NO_PAGE_MODE, clock + crate::cpu::CYCLE),
            _ => (self.peek(address), clock + crate::cpu::CYCLE),
        }
    }

    /// Writes a byte; the access begins at `clock`. Returns the time of its end.
    #[inline(always)]
    pub fn write(&mut self, address: u16, value: u8, clock: i64) -> i64 {
        if address < HIGH {
            self.write_ram(address, value);
            clock + crate::cpu::CYCLE
        } else {
            self.write_high(address, value, clock)
        }
    }

    #[inline(never)]
    fn write_high(&mut self, address: u16, value: u8, clock: i64) -> i64 {
        // Colors are what is written most often, for more of them than the hardware has.
        if matches!(address, 0xFDA0..=0xFDBF) && self.map & MIKEY_OFF == 0 {
            let end = clock + crate::cpu::CYCLE;
            if clock < self.thief.next && end < self.next_event {
                self.idle.dirty = true;
                self.video.set_color(address, value);
                return end;
            }
        }
        self.write_slowly(address, value, clock)
    }

    #[inline(never)]
    fn write_slowly(&mut self, address: u16, value: u8, clock: i64) -> i64 {
        match address {
            0xFC00..=0xFCFF if self.map & SUZY_OFF == 0 => {
                self.write_suzy(address as u8, value, clock)
            }
            0xFD00..=0xFDFF if self.map & MIKEY_OFF == 0 => {
                self.write_mikey(address as u8, value, clock)
            }
            0xFFF9 => {
                self.idle.dirty = true;
                self.map = value;
                self.update_page_mode();
                let clock = clock + crate::cpu::CYCLE;
                // `Cpu::run` has to begin anew.
                self.deadline = clock;
                clock
            }
            _ => {
                self.write_ram(address, value);
                clock + crate::cpu::CYCLE
            }
        }
    }

    pub fn update_page_mode(&mut self) {
        self.paged = self.map & NO_PAGE_MODE == 0;
    }

    #[inline(always)]
    pub fn read_ram(&self, address: u16) -> u8 {
        self.ram[usize::from(address)]
    }

    #[inline(always)]
    pub fn write_ram(&mut self, address: u16, value: u8) {
        let cell = &mut self.ram[usize::from(address)];
        // Writing the same again and again does not end a waiting loop.
        self.idle.dirty |= *cell != value;
        *cell = value;
    }

    /// The program allowed interrupts: one may be waiting. After some instructions the next
    /// one still comes first.
    pub fn irq_allowed(&mut self, clock: i64, after_next: bool) {
        if self.irq != 0 {
            self.deadline = clock;
            if after_next {
                self.uninterruptible_at = clock;
            }
        }
    }

    pub fn irq_forbidden(&mut self, clock: i64) {
        if self.irq != 0 {
            self.deadline = clock;
            self.let_through_at = clock;
        }
    }

    // --- Events ----------------------------------------------------------------------------

    /// Brings Mikey up to `clock` before an access to one of his registers.
    #[inline]
    pub(crate) fn catch_up(&mut self, clock: i64) {
        if clock >= self.next_event {
            self.run_events(clock);
        }
    }

    /// Does all that is due at `clock`.
    #[inline(never)]
    pub(crate) fn run_events(&mut self, clock: i64) {
        // What a loop is waiting for may have come.
        self.idle.dirty = true;
        self.settle(clock);
        while self.next_video() <= clock {
            if self.video.work(&self.ram) {
                self.thief.show_line(clock, self.timers.counters[0].period);
            }
        }
        self.reschedule();
        self.interrupted_at(clock);
    }

    /// Makes the processor stop for what has come up.
    pub(crate) fn interrupted_at(&mut self, clock: i64) {
        if self.uart.interrupt() {
            self.irq |= UART_INTERRUPT;
        }
        self.deadline = if self.irq != 0 || self.sleeping {
            clock
        } else {
            self.working_limit(true)
        };
    }

    /// Accounts for the refreshing of the memory and the display's reading, which have come
    /// first until `clock`. The processor does not notice between accesses to the chips.
    pub(crate) fn yield_memory(&mut self, clock: i64) -> i64 {
        clock + self.lose(clock, true)
    }

    /// Takes what is lost until `clock` and returns how much it is.
    fn lose(&mut self, clock: i64, processor: bool) -> i64 {
        let lost = self.thief.take(clock, processor);
        // This iteration of a loop took longer than the next one will.
        self.idle.dirty |= lost != 0;
        lost
    }

    /// Up to where the processor or the sprite engine can work before `limit` if it has the
    /// memory all the time: the rest is lost.
    pub(crate) fn working_limit(&self, processor: bool) -> i64 {
        let limit = self.limit();
        limit - self.thief.due(limit, processor)
    }

    /// The work has ended at `clock`: adds what was lost.
    pub(crate) fn after_work(&mut self, clock: i64, processor: bool) -> i64 {
        let until = if clock >= self.working_limit(processor) {
            clock.max(self.limit())
        } else {
            clock
        };
        clock + self.lose(until, processor)
    }

    pub(crate) fn limit(&self) -> i64 {
        self.next_event.min(self.frame_end)
    }

    fn next_video(&self) -> i64 {
        let counters = &self.timers.counters;
        self.video.next(&counters[0], &counters[2])
    }

    /// Lets the timers go past all borrows up to `clock`.
    pub(crate) fn settle(&mut self, clock: i64) {
        let last = self.timers.last_borrows(clock);
        let frame = self.timers.counters[2].next;
        for index in 0..SOUND {
            let borrows = self.timers.counters[index].pass(clock);
            if borrows == 0 {
                continue;
            }
            self.irq |= self.timers.interrupt(index);
            match index {
                0 => self.video.pass_lines(borrows),
                2 => self.start_frame(frame),
                BAUD => {
                    let period = self.timers.counters[BAUD].period;
                    self.uart.pass(borrows, period);
                }
                _ => {}
            }
        }
        if last != 0 {
            self.play_sound(clock);
            self.timers.stop(clock);
            self.timers.clock_children_once(last);
            self.timers.start(clock);
        }
    }

    pub(crate) fn play_sound(&mut self, clock: i64) {
        self.sound.play(&mut self.timers, &mut self.synth, clock);
    }

    fn start_frame(&mut self, borrowed_at: i64) {
        let [rows, _, frame, ..] = &self.timers.counters;
        let borrowed_at = if frame.period != 0 {
            frame.next - frame.period
        } else {
            borrowed_at
        };
        let lines = if rows.period != 0 {
            (rows.next - borrowed_at - 1) / rows.period
        } else {
            0
        };
        self.video.start_frame(lines.max(0));
    }

    /// Works out when the next event is.
    pub(crate) fn reschedule(&mut self) {
        let mut next = self.timers.counters[2].next.min(self.next_video());
        for (index, counter) in self.timers.counters.iter().enumerate() {
            if counter.next < next && self.timers.is_watched(index) {
                next = counter.next;
            }
        }
        if let Some(clocks) = self.uart.next() {
            next = next.min(self.timers.counters[BAUD].time_of(clocks));
        }
        self.next_event = next;
    }

    /// Changes the timers' registers at `clock`.
    pub(crate) fn change_timers(&mut self, clock: i64, change: impl FnOnce(&mut Self)) {
        self.settle(clock);
        self.play_sound(clock);
        self.timers.stop(clock);
        change(self);
        self.timers.start(clock);
        self.reschedule();
        self.interrupted_at(clock);
    }
}
