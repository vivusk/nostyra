//! What the built-in BIOS does with the disc drive itself, and starting programs from discs.

use disc_image::iso9660_root::read_extent;

use crate::bios::{place, reg, stub, stub_address};
use crate::console::Console;

const FAILURE: u32 = u32::MAX;
/// No program is larger.
const MAX_PROGRAM: usize = 0x20_0800;

impl Console {
    /// Functions for the disc drive, and for programs on discs.
    pub(crate) fn disc_function(&mut self, number: u32, pc: u32) {
        match number {
            0x41 | 0x42 => {
                let (name, target) = (self.arg(0), self.arg(1));
                let is_loaded = self.load_program(name, target, number == 0x42);
                self.give(is_loaded.into());
            }
            0x43 => {
                let (header, parameters) = (self.arg(0), [self.arg(1), self.arg(2)]);
                self.execute(header, parameters);
            }
            0x51 => self.load_and_execute(pc),
            0xA4 => {
                let extent = self
                    .parse_path(self.arg(0))
                    .and_then(|path| self.find_on_disc(&path.name));
                self.give(extent.map_or(FAILURE, |extent| extent.lba));
            }
            0xA5 => {
                let (count, sector, target) = (self.arg(0), self.arg(1), self.arg(2));
                let is_read = self.read_disc(sector, count, target);
                self.give(if is_read { count } else { FAILURE });
            }
            0xA6 => {
                let status = self.cdrom.status();
                self.cdrom.was_open = self.cdrom.is_open;
                self.give(status.into());
            }
            0x78 => {
                let position = [0, 1, 2].map(|i| self.peek8(self.arg(0).wrapping_add(i)));
                let [m, s, f] = position.map(|n| u32::from(n >> 4) * 10 + u32::from(n & 15));
                self.cdrom.target = (m * 60 + s) * 75 + f;
                self.tell_about_disc(&[0x20]);
            }
            0x7C => {
                let status = self.cdrom.status();
                self.cdrom.was_open = self.cdrom.is_open;
                self.poke8(self.arg(0), status);
                self.tell_about_disc(&[0x20]);
            }
            0x7E => {
                let (count, target) = (self.arg(0), self.arg(1));
                let first = self.cdrom.target.saturating_sub(150);
                let is_read = self.read_disc(first, count, target);
                self.tell_about_disc(if is_read {
                    &[0x20, 0x80, 0x10]
                } else {
                    &[0x8000]
                });
            }
            _ => self.tell_about_disc(&[0x20]),
        }
    }

    /// Marks events as delivered; none of them calls the program.
    fn tell_about_disc(&mut self, specs: &[u32]) {
        for &spec in specs {
            self.mark_event(0xF000_0003, spec);
        }
        self.give(1);
    }

    /// Loads a program's header, and the program itself. The part of the header that
    /// programs know goes to `target`.
    fn load_program(&mut self, name: u32, target: u32, with_body: bool) -> bool {
        let Some(path) = self.parse_path(name) else {
            return false;
        };
        let Some(content) = self.read_program(&path.name) else {
            return false;
        };
        self.poke_bytes(target, &content[0x10..0x4C]);
        if with_body {
            self.place_program(&content);
            self.code.tags.fill(u32::MAX);
        }
        true
    }

    fn read_program(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let extent = self.find_on_disc(name)?;
        let image = &mut self.discs.current_mut()?.image;
        let content = read_extent(image, extent, MAX_PROGRAM).ok()?;
        (content.len() >= 0x800 && content.starts_with(b"PS-X EXE")).then_some(content)
    }

    /// Calls a loaded program.
    fn execute(&mut self, header: u32, [first, second]: [u32; 2]) {
        let field = |console: &Self, offset| console.peek32(header.wrapping_add(offset));
        for (offset, register) in [
            (0x28, reg::SP),
            (0x2C, reg::FP),
            (0x30, reg::GP),
            (0x34, reg::RA),
            (0x38, reg::S0),
        ] {
            self.poke32(header.wrapping_add(offset), self.cpu.r[register]);
        }
        let (clear, size) = (field(self, 0x18), field(self, 0x1C));
        self.fill(clear, 0, size);
        if field(self, 0x20) != 0 {
            let stack = field(self, 0x20).wrapping_add(field(self, 0x24));
            self.cpu.r[reg::SP] = stack;
            self.cpu.r[reg::FP] = stack;
        }
        self.cpu.r[reg::GP] = field(self, 4);
        self.cpu.r[reg::S0] = header;
        self.cpu.r[reg::A0] = first;
        self.cpu.r[reg::A0 + 1] = second;
        let start = field(self, 0);
        self.call(start, stub::PROGRAM_DONE);
    }

    /// The program that `execute` called has returned.
    pub(crate) fn return_from_program(&mut self) {
        let header = self.cpu.r[reg::S0];
        for (offset, register) in [
            (0x28, reg::SP),
            (0x2C, reg::FP),
            (0x30, reg::GP),
            (0x34, reg::RA),
            (0x38, reg::S0),
        ] {
            self.cpu.r[register] = self.peek32(header.wrapping_add(offset));
        }
        self.cpu.pc = self.cpu.r[reg::RA];
        self.give(1);
    }

    fn load_and_execute(&mut self, pc: u32) {
        let (name, base, offset) = (self.arg(0), self.arg(1), self.arg(2));
        let header = place::PROGRAM_HEADER;
        if !self.load_program(name, header, true) {
            return self.halt(pc);
        }
        self.allow_interrupts();
        self.poke32(header + 0x20, base);
        self.poke32(header + 0x24, offset);
        self.execute(header, [1, 0]);
        self.cpu.r[reg::RA] = stub_address(stub::LOST);
    }

    /// Starts the program that the disc in the drive names.
    pub(crate) fn start_disc(&mut self) -> Result<(), String> {
        let mut name = b"PSX.EXE".to_vec();
        let mut settings = [0x10, 4, 0x801F_FF00];
        if let Some(extent) = self.find_on_disc(b"\\SYSTEM.CNF") {
            let image = self.discs.current_mut().map(|disc| &mut disc.image);
            let text = image.and_then(|image| read_extent(image, extent, 0x800).ok());
            let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
            for text in text.lines() {
                let Some((key, value)) = text.split_once('=') else {
                    continue;
                };
                let value = value.trim();
                let number = u32::from_str_radix(
                    value
                        .split(|c: char| !c.is_ascii_hexdigit())
                        .next()
                        .unwrap_or(""),
                    16,
                );
                match (key.trim().to_ascii_uppercase().as_str(), number) {
                    ("BOOT", _) => {
                        let mut words = value.splitn(2, [' ', '\t']);
                        let path = words.next().unwrap_or("");
                        let path = path.split_once(':').map_or(path, |(_, path)| path);
                        name = [b"\\", path.trim_start_matches('\\').as_bytes()].concat();
                        let rest = words.next().unwrap_or("").trim();
                        let length = rest.len().min(0x7F);
                        self.poke_bytes(place::PROGRAM_ARGUMENTS, &rest.as_bytes()[..length]);
                    }
                    ("EVENT", Ok(number)) => settings[0] = number,
                    ("TCB", Ok(number)) => settings[1] = number,
                    ("STACK", Ok(number)) => settings[2] = number,
                    _ => {}
                }
            }
        }
        let content = self.read_program(&name).ok_or_else(|| {
            format!(
                "The disc has no program to start ({}).",
                String::from_utf8_lossy(&name)
            )
        })?;
        let [events, threads, stack] = settings;
        self.configure(events, threads, stack);
        self.place_program(&content);
        let header = place::PROGRAM_HEADER;
        self.poke_bytes(header, &content[0x10..0x4C]);
        if self.peek32(header + 0x20) == 0 || stack != 0 {
            self.poke32(header + 0x20, stack);
            self.poke32(header + 0x24, 0);
        }
        self.execute(header, [1, 0]);
        self.cpu.r[reg::RA] = stub_address(stub::LOST);
        Ok(())
    }
}
