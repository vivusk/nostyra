//! The whole console: runs the program until something else has to happen, and answers its
//! calls of the system.

use std::path::Path;

use crate::bus::Bus;
use crate::clock::{half_cycle, MICROSECOND, PICTURE};
use crate::cpu::{reg, Cpu};
use crate::disc::Disc;
use crate::elf;
use crate::memory::{in_ram, MemoryBox};
use crate::names::escape;
use crate::run::{run, Exit};
use crate::speaker::Speaker;
use crate::stick::Stick;
use crate::system::table::{find, Function};
use crate::system::{
    files, own, status, text, text_of, Kernel, IMPORTS, LIBRARIES, RETURNS, THREADS,
};
use crate::vram::in_vram;

pub const WIDE: usize = 480;
pub const HIGH: usize = 272;

/// Ticks for a call of the system, and for each byte that one fills or copies. These are
/// guesses: they only keep a program from getting work done for nothing.
const CALL_TIME: u64 = 400;
const BYTE_TIME: u64 = 6;

/// Calls without any time between them, after which something must be wrong.
const MOST_CALLS: u32 = 1_000_000;

pub struct Console {
    pub cpu: Cpu,
    pub memory: MemoryBox,
    pub bus: Bus,
    pub kernel: Kernel,
    pub clock: u64,
    /// Ticks of the clock in half a cycle of the processor.
    pub half_cycle: u64,
    /// The function that runs allows callbacks.
    pub with_callbacks: bool,
    pub disc: Option<Disc>,
    pub stick: Stick,
    pub picture: Vec<u32>,
    pub audio: Vec<i16>,
    pub(crate) speaker: Speaker,
    pub message: Option<String>,
    /// For the functions, by the numbers that the program uses.
    functions: Vec<Option<&'static Function>>,
    missing: Vec<u32>,
    /// Gets what the program and the system have to say, for those who look for mistakes.
    pub log: Option<fn(&str)>,
    pub traces_calls: bool,
    program: Vec<u8>,
    program_path: String,
    /// Tells games apart.
    pub id: u64,
    /// A state was loaded, and the date is still that of before.
    pub is_loaded: bool,
}

impl Console {
    /// Starts a game from a disc image, or a program.
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = |error: std::io::Error| error.to_string();
        let mut file = content_file_source::open(path).map_err(text)?;
        let mut head = [0; 40];
        std::io::Read::read_exact(&mut file, &mut head).map_err(text)?;
        if elf::is_program(&head) || head.starts_with(b"\0PBP") || elf::is_encrypted(&head) {
            let mut data = head.to_vec();
            std::io::Read::read_to_end(&mut file, &mut data).map_err(text)?;
            let program = if head.starts_with(b"\0PBP") {
                let place = |at: usize| {
                    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
                        as usize
                };
                let (from, to) = (place(32), place(36).min(data.len()));
                data.get(from..to).ok_or("The file is damaged.")?.to_vec()
            } else {
                data
            };
            return Self::with_program(program);
        }
        drop(file);
        let mut disc = Disc::open(path)?;
        let missing = "This is not a disc for the PSP.";
        let mut program = disc.program("PSP_GAME/SYSDIR/EBOOT.BIN").ok_or(missing)?;
        if elf::is_encrypted(&program) {
            // Some discs have the same program as plain text.
            let plain = disc.program("PSP_GAME/SYSDIR/BOOT.BIN");
            program = plain
                .filter(|program| elf::is_program(program))
                .ok_or_else(elf::encrypted)?;
        }
        Self::start(program, "disc0:/PSP_GAME/SYSDIR/EBOOT.BIN", Some(disc))
    }

    /// Starts a program that comes without a disc.
    pub fn with_program(program: Vec<u8>) -> Result<Self, String> {
        Self::start(program, "ms0:/PSP/GAME/NOSTYRA/EBOOT.PBP", None)
    }

    fn start(program: Vec<u8>, path: &str, disc: Option<Disc>) -> Result<Self, String> {
        if elf::is_encrypted(&program) {
            return Err(elf::encrypted());
        }
        let mut console = Self {
            cpu: Cpu::new(),
            memory: MemoryBox::new(),
            bus: Bus::new(),
            kernel: Kernel::new(),
            clock: 0,
            half_cycle: half_cycle(222),
            with_callbacks: false,
            disc,
            stick: Stick::default(),
            picture: vec![0; WIDE * HIGH],
            audio: Vec::new(),
            speaker: Speaker::default(),
            message: None,
            functions: vec![None; IMPORTS],
            missing: Vec::new(),
            log: None,
            traces_calls: false,
            program: Vec::new(),
            program_path: path.to_owned(),
            id: 0,
            is_loaded: false,
        };
        console.boot(&program)?;
        console.id = program.iter().fold(0xCBF2_9CE4_8422_2325, |id, &byte| {
            (id ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        });
        console.program = program;
        Ok(console)
    }

    fn boot(&mut self, program: &[u8]) -> Result<(), String> {
        for code in [own::THREAD_ENDS, own::CALLBACK_ENDS, own::INTERRUPT_ENDS] {
            self.write_word(RETURNS + code % 16 * 16, code << 6 | 0xC);
        }
        let folder = self.program_path.rsplit_once('/');
        self.kernel.folder = folder
            .and_then(|(folder, _)| text(folder))
            .unwrap_or([0; 128]);
        let program = self.load_program(program)?;
        self.kernel.gp = program.gp;
        self.kernel.program = [program.place[0], program.place[1], program.entry];
        self.kernel.program_name = program.name;
        self.find_functions();
        // The path of the program is its argument.
        let place = RETURNS + 0x100;
        let mut path = self.program_path.clone().into_bytes();
        path.push(0);
        self.write_bytes(place, &path);
        let uid = self.create_thread(program.name, program.entry, 0x20, 0x4_0000, 0x8000_0000);
        self.kernel.first_thread = uid;
        if self.start_thread(uid, path.len() as u32, place) != 0 {
            return Err("The program does not start.".to_owned());
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        self.bus.ge.reset();
        self.memory.parts().forget_everything();
        self.memory.ram.fill(0);
        self.bus.scratch.fill(0);
        let start = self.kernel.start;
        // The files that the program was writing are not complete.
        self.stick.discard_drafts();
        self.kernel = Kernel::new();
        self.kernel.start = start;
        self.cpu = Cpu::new();
        self.speaker = Speaker::default();
        self.clock = 0;
        self.half_cycle = half_cycle(222);
        let program = std::mem::take(&mut self.program);
        // It has started before.
        let _ = self.boot(&program);
        self.program = program;
    }

    /// Looks up the functions for the program's list.
    pub fn find_functions(&mut self) {
        let count = (self.kernel.import_count as usize).min(IMPORTS);
        for (function, hash) in self.functions.iter_mut().zip(&self.kernel.imports) {
            *function = None;
            if *hash != 0 {
                *function = find(*hash);
            }
        }
        for number in 0..count {
            if self.functions[number].is_none() {
                let library = usize::from(self.kernel.import_libraries[number]) % LIBRARIES;
                let library = text_of(&self.kernel.libraries[library]);
                let hash = self.kernel.imports[number];
                self.say(&format!("Nobody has {library} {hash:08x}"));
            }
        }
    }

    pub fn say(&self, text: &str) {
        if let Some(log) = self.log {
            log(text);
        }
    }

    // For the functions of the system.

    /// What the system does with so many bytes takes time.
    pub fn spend(&mut self, bytes: u32) {
        self.clock += u64::from(bytes) * BYTE_TIME;
    }

    /// The bytes from an address to the end of its memory, but not more than `most`. What a
    /// program wants to have there cannot be larger.
    pub fn room(&self, address: u32, most: u32) -> u32 {
        use crate::memory::{RAM, SCRATCH};
        let left = in_ram(address, 1)
            .map(|place| RAM - place)
            .or_else(|| in_vram(address, 1).map(|place| crate::vram::VRAM - place))
            .or_else(|| Bus::in_scratch(address, 1).map(|place| SCRATCH - place));
        most.min(left.unwrap_or(0) as u32)
    }

    /// An argument.
    pub fn a(&self, number: usize) -> u32 {
        self.cpu.argument(number)
    }

    pub fn read_bytes(&mut self, address: u32, size: usize) -> Vec<u8> {
        // Nobody can have more than there is.
        let size = size.min(crate::memory::RAM);
        let mut bytes = vec![0; size];
        if let Some(place) = in_ram(address, size) {
            bytes.copy_from_slice(&self.memory.ram[place..place + size]);
        } else if let Some(place) = in_vram(address, size.min(crate::vram::VRAM)) {
            self.bus.ge.read(place, &mut bytes);
        } else if let Some(place) = Bus::in_scratch(address, size.min(crate::memory::SCRATCH)) {
            let end = (place + size).min(crate::memory::SCRATCH);
            bytes[..end - place].copy_from_slice(&self.bus.scratch[place..end]);
        }
        bytes
    }

    /// Samples from memory, and 0 for those from elsewhere.
    pub fn copy_bytes(&self, address: u32, bytes: &mut [u8]) {
        match in_ram(address, bytes.len()) {
            Some(place) => bytes.copy_from_slice(&self.memory.ram[place..place + bytes.len()]),
            None => bytes.fill(0),
        }
    }

    pub fn write_bytes(&mut self, address: u32, bytes: &[u8]) {
        let size = bytes.len();
        if size == 0 || size > crate::memory::RAM {
            return;
        }
        if let Some(place) = in_ram(address, size) {
            self.memory.parts().write(place, bytes);
        } else if let Some(place) = in_vram(address, size.min(crate::vram::VRAM)) {
            self.bus.ge.write(place, bytes);
        } else if size <= crate::memory::SCRATCH {
            if let Some(place) = Bus::in_scratch(address, size) {
                self.bus.scratch[place..place + size].copy_from_slice(bytes);
            }
        }
    }

    pub fn read_byte(&mut self, address: u32) -> u8 {
        self.read_bytes(address, 1)[0]
    }

    /// From main memory or from the small memory in the processor, where some programs have
    /// their stack.
    pub fn read_word(&self, address: u32) -> u32 {
        let word = |bytes: &[u8]| bytes.first_chunk().map_or(0, |b| u32::from_le_bytes(*b));
        if let Some(place) = in_ram(address, 4) {
            word(&self.memory.ram[place..])
        } else if let Some(place) = Bus::in_scratch(address, 4) {
            word(&self.bus.scratch[place..])
        } else {
            0
        }
    }

    pub fn write_word(&mut self, address: u32, value: u32) {
        self.write_bytes(address, &value.to_le_bytes());
    }

    pub fn read_long(&self, address: u32) -> u64 {
        u64::from(self.read_word(address))
            | u64::from(self.read_word(address.wrapping_add(4))) << 32
    }

    pub fn write_long(&mut self, address: u32, value: u64) {
        self.write_bytes(address, &value.to_le_bytes());
    }

    pub fn fill(&mut self, address: u32, size: u32, value: u8) {
        if size as usize <= crate::memory::RAM {
            self.write_bytes(address, &vec![value; size as usize]);
        }
    }

    fn read_letters(&self, address: u32, most: usize) -> &[u8] {
        let bytes = if let Some(place) = in_ram(address, 1) {
            &self.memory.ram[place..]
        } else if let Some(place) = Bus::in_scratch(address, 1) {
            &self.bus.scratch[place..]
        } else {
            return &[];
        };
        let bytes = &bytes[..bytes.len().min(most)];
        let end = bytes.iter().position(|&byte| byte == 0);
        &bytes[..end.unwrap_or(bytes.len())]
    }

    pub fn read_text(&self, address: u32, most: usize) -> String {
        String::from_utf8_lossy(self.read_letters(address, most)).into_owned()
    }

    /// The name of a file, as `names.rs` has them.
    pub fn read_name(&self, address: u32, most: usize) -> String {
        escape(self.read_letters(address, most))
    }

    /// The name that a program gives to something.
    pub fn name(&self, address: u32) -> [u8; 32] {
        let mut name = [0; 32];
        let text = self.read_text(address, 31);
        for (to, from) in name.iter_mut().zip(text.bytes().take(31)) {
            *to = from;
        }
        name
    }

    // Running.

    pub(crate) fn call(&mut self, code: u32) {
        self.bus.profile.calls += 1;
        self.call_function(code);
        let current = self.kernel.current as usize;
        if self.kernel.in_interrupt || current >= THREADS {
            return;
        }
        let thread = &mut self.kernel.threads[current];
        if thread.status != status::READY {
            // From here on, its registers are with the thread.
            thread.cpu = self.cpu.clone();
            self.kernel.current = THREADS as u32;
        }
    }

    fn call_function(&mut self, code: u32) {
        if files::is_own(code) {
            match code {
                own::THREAD_ENDS => {
                    let result = self.cpu.r[reg::V0];
                    if let Some(number) = self.thread(0) {
                        self.end_thread(number, result);
                        if self.kernel.threads[number].uid == self.kernel.first_thread {
                            self.delete_thread(number);
                        }
                    }
                }
                own::CALLBACK_ENDS => self.end_callback(),
                own::INTERRUPT_ENDS => self.end_interrupt(),
                _ => {}
            }
            return;
        }
        let Some(function) = self.functions.get(code as usize).copied().flatten() else {
            let hash = self.kernel.imports.get(code as usize).copied().unwrap_or(0);
            if !self.missing.contains(&hash) {
                self.missing.push(hash);
                self.say(&format!("Missing function {hash:08x}"));
            }
            self.cpu.r[reg::V0] = 0;
            return;
        };
        if self.traces_calls {
            let arguments = [0, 1, 2, 3, 4].map(|i| self.a(i));
            let thread = self.thread(0).map_or(0, |i| self.kernel.threads[i].uid);
            self.say(&format!(
                "{:9} {thread:x} {} {arguments:x?} from {:x}",
                self.clock / MICROSECOND,
                function.name,
                self.cpu.r[reg::RA],
            ));
        }
        self.clock += CALL_TIME;
        self.with_callbacks = function.with_callbacks;
        let caller = self.kernel.current;
        let result = (function.run)(self);
        self.with_callbacks = false;
        // Some functions let another thread go on at once.
        if self.kernel.current == caller {
            self.cpu.r[reg::V0] = result;
        }
    }

    /// Everything that happens at this time.
    pub(crate) fn check_events(&mut self) {
        self.check_deadlines();
        if self.kernel.drawn_at <= self.clock {
            self.stop_list();
        }
        if self.kernel.next_gap <= self.clock {
            self.begin_gap();
        }
    }

    fn next_event(&self) -> u64 {
        self.next_deadline()
            .min(self.kernel.drawn_at)
            .min(self.kernel.next_gap)
    }

    /// Measures with a clock that tells milliseconds.
    pub fn set_clock(&mut self, clock: fn() -> f64) {
        self.bus.profile.clock = Some(clock);
        self.bus.ge.renderer.set_clock(Some(clock));
    }

    /// How many threads help this one to draw. The pictures are always the same.
    pub fn set_threads(&mut self, helpers: usize) {
        self.bus.ge.renderer.set_threads(helpers);
    }

    /// Runs until the next gap between two pictures begins, and shows the one before it if
    /// somebody wants to see it. Programs may read what they draw, so it is drawn anyway.
    pub fn run_picture(&mut self, video: bool) {
        let end = self.kernel.next_gap;
        let mut calls = 0;
        while self.kernel.next_gap == end {
            self.check_events();
            if self.kernel.next_gap != end {
                break;
            }
            self.start_interrupt();
            let next = self.next_event();
            if !self.switch() {
                // Nobody has anything to do.
                let next = next.max(self.clock + 1);
                self.bus.profile.idle += (next - self.clock) / self.half_cycle;
                self.clock = next;
                continue;
            }
            let limit = (next.saturating_sub(self.clock)).div_ceil(self.half_cycle);
            let mut time = 0;
            let memory = self.memory.parts();
            let exit = run(&mut self.cpu, memory, &mut self.bus, &mut time, limit);
            self.bus.profile.busy += time;
            self.clock += time * self.half_cycle;
            calls = if time > 0 { 0 } else { calls + 1 };
            match exit {
                Exit::Event if calls < MOST_CALLS => {}
                Exit::Call(code) if calls < MOST_CALLS => self.call(code),
                _ => self.stop_lost(),
            }
        }
        self.bus.ge.next_picture();
        self.audio.clear();
        self.speaker.listen(self.clock, &mut self.audio);
        if video {
            self.show();
        }
    }

    /// The program went to a place where it cannot go on.
    fn stop_lost(&mut self) {
        let (pc, ra) = (self.cpu.pc, self.cpu.r[reg::RA]);
        let text = format!("The program is lost at {pc:08x}, called from {ra:08x}");
        self.say(&text);
        if self.message.is_none() {
            self.message = Some(text);
        }
        if self.kernel.in_interrupt {
            self.end_interrupt();
        } else if let Some(number) = self.thread(0) {
            self.end_thread(number, 0x8002_0001);
        }
    }

    /// Whether any thread is left.
    pub fn is_alive(&self) -> bool {
        self.kernel.threads.iter().any(|thread| thread.uid != 0)
    }

    pub fn pictures(&self) -> u64 {
        self.kernel.next_gap / PICTURE
    }
}
