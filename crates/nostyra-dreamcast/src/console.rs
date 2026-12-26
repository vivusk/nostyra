//! The whole machine.

use std::io::Read;
use std::path::Path;

use crate::bios;
use crate::bus::{Bus, CLOCK};
use crate::cpu::Cpu;
use crate::disc::Discs;
use crate::memory::MemoryBox;
use crate::output::{show, Picture};
use crate::profile::Unit;
use crate::run::run;

pub const SAMPLE_RATE: u32 = 44_100;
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
}

impl Console {
    /// Opens a disc image, a list of them, or an ELF file.
    pub fn open(path: &Path) -> Result<Self, String> {
        let extension = path.extension().unwrap_or_default();
        if extension.eq_ignore_ascii_case("elf") {
            let mut program = Vec::new();
            content_file_source::open(path)
                .and_then(|file| file.take(LARGEST_PROGRAM).read_to_end(&mut program))
                .map_err(|error| error.to_string())?;
            return Self::with_program(program);
        }
        let mut discs = Discs::open(path)?;
        let disc = discs.disc().ok_or("There is no disc.")?;
        let (id, region) = (disc.id, disc.region());
        Self::new(discs, None, id, region)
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
        };
        console.bus.drive.discs = discs;
        console.start()?;
        Ok(console)
    }

    /// Puts the program into a new machine.
    fn start(&mut self) -> Result<(), String> {
        self.bus.flash = bios::new_settings(self.region);
        let mut memory = self.memory.parts();
        bios::start(&mut self.cpu, &mut memory, &self.bus.flash);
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
        self.bus.start_video();
        Ok(())
    }

    /// Turns it off and on again. The disc and the drawing threads stay.
    pub fn reset(&mut self) {
        let old = std::mem::take(&mut self.bus);
        self.bus.drive.discs = old.drive.discs;
        self.bus.pvr.renderer = old.pvr.renderer;
        self.bus.pvr.vram.touch_all();
        self.bus.pvr.renderer.forget(&mut self.bus.pvr.vram);
        self.bus.profile = old.profile;
        self.cpu = Cpu::new();
        self.clock = 0;
        let mut memory = self.memory.parts();
        memory.ram.fill(0);
        memory.forget_everything();
        if let Err(error) = self.start() {
            self.message = Some(error);
        }
    }

    /// Draws on so many threads besides this one.
    pub fn set_threads(&mut self, count: usize) {
        let pvr = &mut self.bus.pvr;
        pvr.renderer.set_threads(count, &mut pvr.vram);
    }

    /// Runs until the beam has drawn a picture.
    pub fn run_picture(&mut self, wants_video: bool, wants_audio: bool) {
        let start = self.clock;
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
        self.audio.clear();
        if wants_audio {
            let samples = |time: u64| time * u64::from(SAMPLE_RATE) / CLOCK;
            let count = samples(self.clock) - samples(start);
            self.audio.resize(2 * count as usize, 0);
        }
        if wants_video {
            self.show();
        }
    }

    /// Reads the picture that is on the screen now.
    pub fn show(&mut self) {
        let shown = [crate::pvr::reg::SHOW_1, crate::pvr::reg::SHOW_2]
            .map(|register| self.bus.pvr.registers.get(register) & 0x007F_FFFC | 1 << 24);
        for place in shown {
            // A tile further inside, for pictures that begin somewhere else.
            self.bus.settle_pictures(place);
            self.bus.settle_pictures(place + 0x2_0000);
        }
        let start = self.bus.profile.start();
        show(
            &self.bus.pvr.registers,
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
            "pc {:08X} pr {:08X} sr {:08X} r {:08X?}\nspc {:08X} vbr {:08X} intevt {:X} expevt {:X} interrupts {:?} {:08X} masks {:08X?}",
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
        )
    }

    /// What the last `frames` frames took, one line for each kind of work.
    pub fn take_costs(&mut self, frames: u32) -> String {
        let per_frame = |value: f64| value / f64::from(frames.max(1));
        let work = std::mem::take(&mut self.bus.pvr.renderer.work);
        let profile = &mut self.bus.profile;
        let mut text = String::new();
        for (name, time) in ["tiles", "prepare", "draw", "show"]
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
