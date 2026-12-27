//! Starting programs, from a disc or a file.

use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::disc::Disc;
use crate::state;
use std::path::Path;

/// A program out of an ELF file.
struct Program {
    entry: u32,
    parts: Vec<(u32, Vec<u8>)>,
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn parse(data: &[u8]) -> Option<Program> {
    if data.get(..4)? != b"\x7FELF" || half(data, 18)? != 8 {
        return None;
    }
    let table = word(data, 28)? as usize;
    let (size, count) = (half(data, 42)? as usize, half(data, 44)? as usize);
    let mut parts = Vec::new();
    for i in 0..count.min(64) {
        let at = table.checked_add(i * size)?;
        if word(data, at)? != 1 {
            continue;
        }
        let from = word(data, at + 4)? as usize;
        let to = word(data, at + 8)?;
        let (in_file, in_memory) = (word(data, at + 16)?, word(data, at + 20)?);
        if in_memory as usize > RAM_BYTES {
            return None;
        }
        let end = from.checked_add(in_file as usize)?;
        let mut part = data.get(from..end)?.to_vec();
        part.resize(in_memory.max(in_file) as usize, 0);
        parts.push((to, part));
    }
    Some(Program {
        entry: word(data, 24)?,
        parts,
    })
}

impl Console {
    /// Puts a program into memory. Gives its entry.
    pub fn load_program_file(&mut self, data: &[u8]) -> Result<u32, String> {
        let program = parse(data).ok_or("not a program for this console")?;
        for (to, part) in &program.parts {
            let place = (to & 0x1FFF_FFFF) as usize;
            let memory = self.memory[..RAM_BYTES].get_mut(place..place + part.len());
            memory
                .ok_or("a part of the program lies outside of memory")?
                .copy_from_slice(part);
            self.memory_changed(*to, part.len() as u32);
        }
        self.code_changed();
        Ok(program.entry)
    }

    /// Starts a disc or a program file.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let is_program = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("elf"));
        if is_program {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            self.game = state::sum(&data);
            let entry = self.load_program_file(&data)?;
            self.start_program(entry, 0, vec!["host:program.elf".into()]);
            return Ok(());
        }
        let mut disc = Disc::open(path)?;
        // The description of the whole disc: its name, its size and when it was made.
        self.game = state::sum(&disc.sector(16));
        let boot = disc
            .boot_path()
            .ok_or("the disc does not start on this console")?;
        self.side.disc = Some(disc);
        self.side.start_system();
        self.side.started();
        self.start_from_disc(&boot, vec![boot.clone()])
    }

    fn start_from_disc(&mut self, path: &str, arguments: Vec<String>) -> Result<(), String> {
        let disc = self.side.disc.as_mut().ok_or("no disc")?;
        let file = disc
            .find(path)
            .ok_or_else(|| format!("{path} is not on the disc"))?;
        let data = disc.read(file);
        let entry = self.load_program_file(&data)?;
        self.start_program(entry, 0, arguments);
        Ok(())
    }

    /// A program starts another one from the disc.
    pub fn run_other(&mut self, path: &str, arguments: Vec<String>) {
        self.note(|| format!("starts {path}"));
        let all = [vec![path.to_string()], arguments].concat();
        if let Err(error) = self.start_from_disc(path, all) {
            self.note(|| error);
            self.halted = true;
        }
    }
}
