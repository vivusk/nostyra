//! Everything outside of the processor and main memory, by address and by time.

use crate::aica::Aica;
use crate::asic::{normal, Asic};
use crate::fpu::Sines;
use crate::gdrom::GdRom;
use crate::maple::Maple;
use crate::memory::Memory;
use crate::onchip::OnChip;
use crate::profile::Profile;
use crate::pvr::Pvr;
use crate::wait::Watch;

/// Half cycles of the SH-4 per second.
pub const CLOCK: u64 = 400_000_000;
pub const NEVER: u64 = u64::MAX;

/// What can happen at a time of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Event {
    Line,
    Timer0,
    Timer1,
    Timer2,
    /// Lists for the graphics chip have arrived.
    Lists,
    PictureDone,
    PvrDma,
    MapleDone,
    Drive,
    SoundDma,
    Sound,
    /// A sector of music from the disc has begun.
    Music,
    /// The drive closes.
    Tray,
}

pub const EVENTS: usize = 13;

pub struct Bus {
    /// The time for whoever is asked something by the processor.
    pub now: u64,
    /// The main loop stops when the clock reaches this.
    pub next_event: u64,
    pub due: [u64; EVENTS],
    pub asic: Asic,
    pub onchip: OnChip,
    pub pvr: Pvr,
    pub maple: Maple,
    pub drive: GdRom,
    pub aica: Aica,
    /// Memory for settings, 128 KiB.
    pub flash: Vec<u8>,
    /// Half of the data cache, used as memory.
    pub own_cache: Box<[u8; 0x2000]>,

    // Not part of a state.
    pub sines: Sines,
    /// The program is over, and the console would show its menu.
    pub is_over: bool,
    pub watch: Watch,
    /// The time at the end of the run that the processor is in.
    pub run_ends: u64,
    has_new_code: bool,
    has_fault: bool,
    pub profile: Profile,
    pub messages: Messages,
}

/// What a program would read from now on until another time, if no event comes.
pub enum Look {
    Same(u32),
    Between(u32, u32),
    /// It changes at this time.
    SameUntil(u64),
    /// Reading changes something, or nobody can say.
    Unknown,
}

/// What a programmer wants to know: calls and addresses that are not there.
#[derive(Default)]
pub struct Messages {
    pub is_on: bool,
    seen: std::collections::BTreeSet<String>,
    line: String,
}

impl Messages {
    /// A byte for the serial port.
    pub fn print(&mut self, byte: u8) {
        if !self.is_on {
            return;
        }
        if byte == b'\n' || self.line.len() > 200 {
            eprintln!("serial: {}", self.line);
            self.line.clear();
        } else {
            self.line.push(byte.into());
        }
    }

    /// Prints each message once.
    pub fn note(&mut self, text: impl FnOnce() -> String) {
        if self.is_on {
            let text = text();
            if self.seen.len() < 2000 && self.seen.insert(text.clone()) {
                eprintln!("{text}");
            }
        }
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus {
    pub fn new() -> Self {
        Self {
            now: 0,
            next_event: 0,
            due: [NEVER; EVENTS],
            asic: Asic::new(),
            onchip: OnChip::new(),
            pvr: Pvr::new(),
            maple: Maple::new(),
            drive: GdRom::default(),
            aica: Aica::new(),
            flash: vec![0xFF; 0x2_0000],
            own_cache: Box::new([0; 0x2000]),
            sines: Sines::new(),
            is_over: false,
            watch: Watch::new(),
            run_ends: 0,
            has_new_code: false,
            has_fault: false,
            profile: Profile::default(),
            messages: Messages::default(),
        }
    }

    /// Puts back what follows from the rest of a state.
    pub fn after_loading(&mut self, clock: u64) {
        self.mend_times(clock);
        self.aica.after_loading(clock);
        self.watch.forget();
        (self.has_new_code, self.has_fault) = (false, false);
        self.pvr.tiles.after_loading();
        self.pvr.vram.touch_all();
        self.pvr.renderer.forget(&mut self.pvr.vram);
    }

    /// Every machine that is saved has handled what was due, and its beam and sound chip come
    /// back soon. A damaged state may say otherwise: then a picture would never end, or a
    /// timer would have to run through years. A good one does not change here.
    fn mend_times(&mut self, clock: u64) {
        self.now = clock;
        self.pvr.mend_times(clock);
        self.onchip.mend_times(clock);
        for due in &mut self.due {
            *due = (*due).max(clock);
        }
        for event in [Event::Line, Event::Sound] {
            let due = &mut self.due[event as usize];
            if *due > clock + CLOCK {
                *due = clock;
            }
        }
        let first = self.due.iter().copied().min().unwrap_or(NEVER);
        self.next_event = self.next_event.min(first);
    }

    pub fn schedule(&mut self, event: Event, time: u64) {
        self.due[event as usize] = time;
        self.next_event = self.next_event.min(time);
    }

    /// Something may have to happen before the next instruction.
    pub fn look_now(&mut self) {
        self.next_event = 0;
    }

    pub fn looks_at_fault(&mut self) {
        self.has_fault = true;
    }

    pub fn code_changed(&mut self, has_changed: bool) {
        self.has_new_code |= has_changed;
    }

    /// Whether the main loop has to look at something. Forgets it.
    #[inline(always)]
    pub fn wants_attention(&mut self) -> bool {
        let wants = self.has_fault | self.has_new_code | (self.now >= self.next_event);
        self.has_fault = false;
        self.has_new_code = false;
        wants
    }

    pub fn report_fault(&mut self, code: u32, address: u32) {
        self.messages
            .note(|| format!("exception {code:03X} at {address:08X}"));
    }

    pub fn lose_program(&mut self, address: u32) {
        self.messages
            .note(|| format!("the program has left memory: {address:08X}"));
    }

    pub fn count_waiting(&mut self, time: u64) {
        self.profile.waiting += time;
    }

    pub fn interrupt(&mut self, which: u32) {
        self.asic.happen(which);
        self.look_now();
    }

    pub fn read(&mut self, memory: Memory<'_>, address: u32, size: u32) -> u32 {
        if address >= 0xE000_0000 {
            return self.read_onchip(address, size);
        }
        let place = address & 0x1FFF_FFFF;
        match place >> 26 {
            0 => self.read_devices(memory, place & 0x01FF_FFFF, size),
            1 => {
                self.settle_pictures(place, size);
                self.pvr.vram.read(place, size)
            }
            7 if address >> 26 == 0x1F => self.read_own_cache(address, size),
            7 => self.read_onchip(address | 0xE000_0000, size),
            _ => {
                self.unknown("read", address, size);
                0
            }
        }
    }

    /// Looks at registers without changing anything.
    pub fn look_at(
        &mut self,
        memory: Memory<'_>,
        address: u32,
        size: u32,
        from: u64,
        to: u64,
    ) -> Look {
        if address >= 0xFF00_0000 {
            if let Some((first, last)) = self.onchip.counts_between(address, from, to) {
                return if size == 4 && last <= first {
                    Look::Between(last, first)
                } else {
                    Look::Unknown
                };
            }
        }
        let place = address & 0x1FFF_FFFF;
        let changes_at = match place {
            _ if (0xFFD8_0000..0xFFD9_0000).contains(&address) => u64::MAX,
            0x005F_6800..=0x005F_7FFF if !Asic::is_drive(place) => u64::MAX,
            0x005F_8000..=0x005F_9FFF => self.pvr_changes_at(place & 0x1FFC, from),
            _ => return Look::Unknown,
        };
        if to >= changes_at {
            return Look::SameUntil(changes_at);
        }
        let now = std::mem::replace(&mut self.now, from);
        let value = self.read(memory, address, size);
        self.now = now;
        Look::Same(value)
    }

    pub fn write(&mut self, memory: Memory<'_>, address: u32, size: u32, value: u32) {
        if address >= 0xE000_0000 {
            return self.write_onchip(memory, address, size, value);
        }
        let place = address & 0x1FFF_FFFF;
        match place >> 26 {
            0 => self.write_devices(memory, place & 0x01FF_FFFF, size, value),
            1 => {
                self.settle_pictures(place, size);
                self.pvr.vram.write(place, size, value);
            }
            7 if address >> 26 == 0x1F => {
                let at = self.own_cache_place(address);
                for i in 0..size as usize {
                    self.own_cache[(at + i) & 0x1FFF] = (value >> (8 * i)) as u8;
                }
            }
            7 => self.write_onchip(memory, address | 0xE000_0000, size, value),
            _ => self.unknown("write", address, size),
        }
    }

    pub fn unknown(&mut self, what: &str, address: u32, size: u32) {
        self.messages
            .note(|| format!("{what} of {size} bytes at {address:08X}: nothing there"));
    }

    /// The two halves are told apart by one bit or another, as a program chooses.
    fn own_cache_place(&self, address: u32) -> usize {
        let half = if self.onchip.cache_control & 0x80 != 0 {
            address >> 25
        } else {
            address >> 13
        };
        ((half & 1) << 12 | address & 0xFFF) as usize
    }

    fn read_own_cache(&self, address: u32, size: u32) -> u32 {
        let at = self.own_cache_place(address);
        (0..size as usize).fold(0, |value, i| {
            value | u32::from(self.own_cache[(at + i) & 0x1FFF]) << (8 * i)
        })
    }

    fn read_devices(&mut self, memory: Memory<'_>, place: u32, size: u32) -> u32 {
        let whole = |value: u32| value >> (8 * (place & 3));
        match place {
            0x005F_6800..=0x005F_7FFF => whole(self.read_system(place & !3)),
            0x005F_8000..=0x005F_9FFF => whole(self.read_pvr(place & 0x1FFC)),
            0x0020_0000..=0x0021_FFFF => {
                let at = place as usize & 0x1_FFFF;
                (0..size as usize).fold(0, |value, i| {
                    let byte = self.flash.get(at + i).copied().unwrap_or(0xFF);
                    value | u32::from(byte) << (8 * i)
                })
            }
            0x0070_0000..=0x0070_FFFF => self.aica.read(place & 0xFFFF, self.now),
            0x0071_0000..=0x0071_000B => self.aica.read_calendar(place & 15, self.now),
            0x0080_0000..=0x00FF_FFFF => self.aica.read_memory(place, size, self.now),
            // No modem.
            0x0060_0000..=0x0060_07FF => 0,
            _ => {
                let _ = memory;
                self.unknown("read", place, size);
                0
            }
        }
    }

    fn write_devices(&mut self, memory: Memory<'_>, place: u32, size: u32, value: u32) {
        match place {
            0x005F_6800..=0x005F_7FFF => self.write_system(memory, place & !3, value),
            0x005F_8000..=0x005F_9FFF => self.write_pvr(place & 0x1FFC, value),
            0x0070_0000..=0x0070_FFFF => {
                self.aica.write(place & 0xFFFF, size, value, self.now);
                self.after_sound();
            }
            0x0071_0000..=0x0071_000B => self.aica.write_calendar(place & 15, value, self.now),
            0x0080_0000..=0x00FF_FFFF => {
                self.aica.write_memory(place, size, value, self.now);
            }
            _ => self.unknown("write", place, size),
        }
    }

    /// Handles what is due. True at the end of a picture.
    pub fn handle_events(&mut self, mut memory: Memory<'_>, now: u64) -> bool {
        self.now = now;
        let mut is_end = false;
        while let Some(event) = self.next_due(now) {
            let time = std::mem::replace(&mut self.due[event as usize], NEVER);
            match event {
                Event::Line => is_end |= self.begin_line(time),
                Event::Timer0 => self.timer_ends(0, time),
                Event::Timer1 => self.timer_ends(1, time),
                Event::Timer2 => self.timer_ends(2, time),
                Event::Lists => {
                    let lists = std::mem::take(&mut self.pvr.finished_lists);
                    for which in 0..32 {
                        if lists >> which & 1 != 0 {
                            self.interrupt(which);
                        }
                    }
                }
                Event::PictureDone => {
                    for which in [normal::DRAWN_VIDEO, normal::DRAWN_ISP, normal::DRAWN_TSP] {
                        self.interrupt(which);
                    }
                }
                Event::PvrDma => self.finish_pvr_dma(),
                Event::MapleDone => self.finish_maple(),
                Event::Drive => self.drive_event(memory.again(), time),
                Event::SoundDma => self.finish_sound_dma(),
                Event::Sound => self.sound_event(time),
                Event::Music => self.music_event(time),
                Event::Tray => self.tray_event(),
            }
        }
        self.next_event = self.due.iter().copied().min().unwrap_or(NEVER);
        is_end
    }

    /// The first event that is due, so that they come in order.
    fn next_due(&self, now: u64) -> Option<Event> {
        const ALL: [Event; EVENTS] = [
            Event::Line,
            Event::Timer0,
            Event::Timer1,
            Event::Timer2,
            Event::Lists,
            Event::PictureDone,
            Event::PvrDma,
            Event::MapleDone,
            Event::Drive,
            Event::SoundDma,
            Event::Sound,
            Event::Music,
            Event::Tray,
        ];
        let first = ALL
            .into_iter()
            .min_by_key(|event| self.due[*event as usize])?;
        (self.due[first as usize] <= now).then_some(first)
    }

    /// The most important interrupt that waits: level and code.
    pub fn pending_interrupt(&self) -> Option<(u32, u32)> {
        let external = self.asic.level();
        let own = self.onchip.pending();
        match (external, own) {
            (Some(external), Some(own)) if own.0 > external.0 => Some(own),
            (None, own) => own,
            (external, _) => external,
        }
    }
}
