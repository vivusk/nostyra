//! The whole machine.

use std::io::Read;
use std::path::Path;

use crate::bios;
use crate::bus::{Bus, Event, NEVER};
use crate::cpu::Cpu;
use crate::disc::Discs;
use crate::memory::MemoryBox;
use crate::output::{show, shown_areas, Picture};
use crate::profile::Unit;
use crate::run::run;

/// More than fits into memory, with everything for a debugger.
const LARGEST_PROGRAM: u64 = 64 << 20;

pub struct Console {
    pub cpu: Cpu,
    pub memory: MemoryBox,
    pub bus: Bus,
    /// Half cycles of the SH-4 since the start.
    pub clock: u64,
    pub picture: Picture,
    pub audio: Vec<i16>,
    /// A program without a disc.
    program: Option<Vec<u8>>,
    /// Tells games apart, for states.
    pub id: u64,
    pub region: u8,
    pub message: Option<String>,
    /// The files for the memory cards.
    pub save_names: [String; 4],
}

/// Of the files for the memory cards.
fn names(product: &str, game: &str) -> [String; 4] {
    std::array::from_fn(|port| crate::vmu::file_name(product, game, port))
}

impl Console {
    /// Opens a disc image, a list of them, or an ELF file.
    pub fn open(path: &Path) -> Result<Self, String> {
        let extension = path.extension().unwrap_or_default();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        if extension.eq_ignore_ascii_case("elf") {
            let mut program = Vec::new();
            content_file_source::open(path)
                .and_then(|file| file.take(LARGEST_PROGRAM).read_to_end(&mut program))
                .map_err(|error| error.to_string())?;
            let mut console = Self::with_program(program)?;
            console.save_names = names("", &stem);
            return Ok(console);
        }
        let mut discs = Discs::open(path)?;
        let disc = discs.disc().ok_or("There is no disc.")?;
        let (id, region) = (disc.id, disc.region());
        let save_names = names(&disc.product(), &stem);
        let mut console = Self::new(discs, None, id, region)?;
        console.save_names = save_names;
        Ok(console)
    }

    pub fn with_program(program: Vec<u8>) -> Result<Self, String> {
        let id = program
            .iter()
            .fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
            });
        Self::new(Discs::default(), Some(program), id, b'U')
    }

    fn new(discs: Discs, program: Option<Vec<u8>>, id: u64, region: u8) -> Result<Self, String> {
        let mut console = Self {
            cpu: Cpu::new(),
            memory: MemoryBox::new(),
            bus: Bus::new(),
            clock: 0,
            picture: Picture::default(),
            audio: Vec::new(),
            program,
            id,
            region,
            message: None,
            save_names: names("", "nostyra"),
        };
        console.bus.drive.discs = discs;
        console.start()?;
        Ok(console)
    }

    /// Turns a new machine on. If its program cannot be started, it runs all the same: it
    /// waits in the menu for another disc.
    fn start(&mut self) -> Result<(), String> {
        self.bus.flash = bios::new_settings(self.region);
        let result = self.load_program();
        // The head of a disc would cover some of this.
        bios::start(&mut self.cpu, &mut self.memory.parts(), &self.bus.flash);
        if result.is_err() {
            bios::enter_menu(&mut self.cpu);
            self.bus.drive.is_refused = true;
        }
        self.bus.start_video();
        self.bus.schedule(Event::Sound, 0);
        result
    }

    fn load_program(&mut self) -> Result<(), String> {
        let mut memory = self.memory.parts();
        if let Some(program) = &self.program {
            for (address, data) in
                elf_parts(program).ok_or("This is not a program for the Dreamcast.")?
            {
                memory.write(address, data);
            }
        } else if let Some(disc) = self.bus.drive.discs.disc() {
            let program = disc.program()?;
            memory.write(bios::HEAD_AT, &disc.head);
            memory.write(bios::PROGRAM_AT, &program);
        }
        Ok(())
    }

    /// Turns it off and on again. The disc, the memory cards, the calendar with its battery
    /// and the drawing threads stay.
    pub fn reset(&mut self) {
        let old = std::mem::take(&mut self.bus);
        self.bus.drive.discs = old.drive.discs;
        self.bus.drive.discs.is_out = false;
        self.bus.maple.cards = old.maple.cards;
        self.bus.pvr.renderer = old.pvr.renderer;
        self.bus.pvr.vram.touch_all();
        self.bus.pvr.renderer.forget(&mut self.bus.pvr.vram);
        self.bus.profile = old.profile;
        let calendar = old.aica.seconds(self.clock);
        self.bus.aica.set_calendar(calendar, 0);
        self.cpu = Cpu::new();
        self.clock = 0;
        let mut memory = self.memory.parts();
        memory.ram.fill(0);
        memory.forget_everything();
        if let Err(error) = self.start() {
            let error = error.trim_end_matches('.');
            self.message = Some(format!(
                "This disc cannot be started: {error}. Try another one."
            ));
        }
    }

    /// Draws on so many threads besides this one.
    pub fn set_threads(&mut self, count: usize) {
        let pvr = &mut self.bus.pvr;
        pvr.renderer.set_threads(count, &mut pvr.vram);
    }

    /// Runs until the beam has drawn a picture.
    pub fn run_picture(&mut self, wants_video: bool, wants_audio: bool) {
        loop {
            let is_end = self.bus.handle_events(self.memory.parts(), self.clock);
            if let Some((level, code)) = self.bus.pending_interrupt() {
                if self.cpu.accepts(level) {
                    self.cpu.interrupt(code);
                }
            }
            if is_end {
                break;
            }
            if self.cpu.sleeps {
                self.clock = self.clock.max(self.bus.next_event);
            } else {
                run(
                    &mut self.cpu,
                    self.memory.parts(),
                    &mut self.bus,
                    &mut self.clock,
                );
            }
        }
        self.bus.now = self.clock;
        self.bus.maple_at_picture_end(&mut self.memory.parts());
        self.bus.aica.finish(self.clock);
        let chip = &mut self.bus.aica.chip;
        self.bus.profile.time[Unit::Effects as usize] += std::mem::take(&mut chip.effects_time);
        chip.clock = self.bus.profile.clock;
        self.audio.clear();
        if wants_audio {
            std::mem::swap(&mut self.audio, &mut self.bus.aica.chip.heard);
        }
        self.bus.aica.chip.heard.clear();
        if wants_video {
            self.show();
        }
        // The menu goes on asking until there is a disc that may start.
        let drive = &mut self.bus.drive;
        if std::mem::take(&mut self.bus.is_over)
            && !drive.is_refused
            && drive.discs.disc().is_some()
        {
            self.reset();
        }
    }

    /// Reads the picture that is on the screen now.
    pub fn show(&mut self) {
        // A picture that the machine is not done with yet comes too late for the beam. What was
        // there before is shown then, and nobody has to wait.
        if self.bus.due[Event::PictureDone as usize] == NEVER {
            for (place, size) in shown_areas(&self.bus.pvr.registers) {
                self.bus.settle_pictures(place, size);
            }
        }
        let start = self.bus.profile.start();
        show(
            &self.bus.pvr.registers,
            self.bus.pvr.field(),
            &self.bus.pvr.vram,
            &mut self.picture,
        );
        self.bus.profile.stop(Unit::Show, start);
    }
}

/// For those who measure and search.
impl Console {
    /// Where the processor is.
    pub fn describe(&self) -> String {
        let cpu = &self.cpu;
        format!(
            "pc {:08X} pr {:08X} sr {:08X} r {:08X?}\nspc {:08X} vbr {:08X} intevt {:X} expevt {:X} interrupts {:?} {:08X} masks {:08X?}\nscreen and picture {:X?}",
            cpu.pc,
            cpu.pr,
            cpu.status(),
            cpu.r,
            cpu.spc,
            cpu.vbr,
            cpu.intevt,
            cpu.expevt,
            self.bus.pending_interrupt(),
            self.bus.asic.normal,
            [0x110, 0x120, 0x130].map(|offset| self.bus.asic.register(offset)),
            [
                0x44, 0x48, 0x4C, 0x50, 0x54, 0x5C, 0x60, 0x64, 0x68, 0x6C, 0xD0, 0xF4, 0x118
            ]
            .map(|offset| (offset, self.bus.pvr.registers.get(offset))),
        )
    }

    /// What the last `frames` frames took, one line for each kind of work.
    pub fn take_costs(&mut self, frames: u32) -> String {
        let per_frame = |value: f64| value / f64::from(frames.max(1));
        let work = std::mem::take(&mut self.bus.pvr.renderer.work);
        let profile = &mut self.bus.profile;
        let mut text = String::new();
        for (name, time) in ["tiles", "prepare", "draw", "show", "effects"]
            .iter()
            .zip(profile.time)
        {
            text += &format!("        {name:<8} {:7.3} ms\n", per_frame(time));
        }
        let counts = [
            ("pictures", profile.pictures),
            ("instructions", profile.instructions),
            ("waiting", profile.waiting / 2),
            ("faces", work.faces),
            ("opaque", work.opaque),
            ("translucent", work.translucent),
            ("groups", work.groups),
        ];
        for (name, count) in counts {
            text += &format!("        {name:<12} {:12.1}\n", per_frame(count as f64));
        }
        #[cfg(feature = "profile")]
        {
            let mut kinds: Vec<_> = profile.kinds.iter().zip(crate::op::NAMES).collect();
            kinds.sort_unstable_by(|a, b| b.cmp(a));
            for (count, name) in kinds.into_iter().take(40) {
                let share = *count as f64 * 100.0 / profile.instructions.max(1) as f64;
                text += &format!("        {name:<14} {share:5.1} %\n");
            }
            profile.kinds.clear();
        }
        profile.time = Default::default();
        (profile.pictures, profile.instructions, profile.waiting) = (0, 0, 0);
        text
    }
}

/// The parts of a program file that go to memory. `None` if it is damaged.
fn elf_parts(file: &[u8]) -> Option<Vec<(u32, &[u8])>> {
    let half = |at: usize| Some(u16::from_le_bytes(*file.get(at..)?.first_chunk()?));
    let word = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?));
    // 32 bits, little-endian, SuperH.
    if !file.starts_with(b"\x7FELF\x01\x01") || half(18)? != 42 {
        return None;
    }
    let (table, size, count) = (word(28)? as usize, half(42)?, half(44)?);
    let mut parts = Vec::new();
    for i in 0..usize::from(count) {
        let at = table.checked_add(i * usize::from(size))?;
        if word(at)? != 1 {
            continue;
        }
        let (start, bytes) = (word(at + 4)? as usize, word(at + 16)? as usize);
        let data = file.get(start..start.checked_add(bytes)?)?;
        parts.push((word(at + 8)?, data));
    }
    Some(parts)
}
