//! What the console's own start-up program leaves behind: the game's program in memory,
//! the disc's list of files, and the values at the bottom of memory.

use crate::console::{Console, CYCLES_PER_TICK};
use crate::cpu::msr;
use crate::disc::Disc;
use crate::model::{place_of, Model, RAM_BYTES};
use crate::wii::Kind;

const CPU_HZ: u64 = Model::GameCube.hz();

const BASE: u32 = 0x8000_0000;

pub(crate) fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_be_bytes)
}

/// The length of a program, by its first 0x100 bytes.
pub(crate) fn program_bytes(layout: &[u8]) -> Result<usize, String> {
    let ends = (0..18).map(|i| word(layout, i * 4).saturating_add(word(layout, 0x90 + i * 4)));
    let length = ends.max().unwrap_or(0) as usize;
    if length > RAM_BYTES {
        return Err("damaged program".into());
    }
    Ok(length)
}

impl Console {
    /// Starts the game on a disc.
    pub fn start_disc(&mut self, mut disc: Disc) -> Result<(), String> {
        let read = |disc: &mut Disc, at: u32, bytes: usize| {
            let mut data = vec![0; bytes];
            disc.read(u64::from(at), &mut data)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(data)
        };
        let head = read(&mut disc, 0, 0x2440)?;
        match (Kind::of(&head), self.hw.model) {
            (Some(Kind::GameCube), Model::GameCube) => {}
            (Some(Kind::Wii), Model::Wii) => return self.start_wii_disc(disc),
            _ => return Err("not a GameCube disc".into()),
        }
        let program_at = word(&head, 0x420);
        let (files_at, files_bytes, files_max) =
            (word(&head, 0x424), word(&head, 0x428), word(&head, 0x42C));
        if files_max as usize > RAM_BYTES / 2 || files_bytes > files_max {
            return Err("damaged list of files".into());
        }
        let layout = read(&mut disc, program_at, 0x100)?;
        let program = read(&mut disc, program_at, program_bytes(&layout)?)?;
        self.prepare();
        self.game.copy_from_slice(&head[..8]);
        self.start_program(&program)?;
        let files_to = (RAM_BYTES as u32 - files_max) & !31;
        let files = read(&mut disc, files_at, files_bytes as usize)?;
        self.put_block(files_to, &files);
        let info_to = files_to - 0x2000;
        self.put_block(info_to, &head[0x440..0x2440]);
        self.put_block(0, &head[..0x20]);
        for (at, value) in [
            (0x34, BASE | info_to),
            (0x38, BASE | files_to),
            (0x3C, files_max),
            (0xEC, BASE | info_to),
            (0xF4, BASE | info_to),
        ] {
            self.put_word(at, value);
        }
        // The disc says for which country it is, and a console of that country starts it.
        match word(&head, 0x458) {
            0 => self.hw.set(0x206E, 2),
            2 => self.put_word(0xCC, 1),
            _ => {}
        }
        self.disc = Some(disc);
        Ok(())
    }

    /// Starts a program without a disc.
    pub fn start_dol(&mut self, program: &[u8]) -> Result<(), String> {
        self.prepare();
        self.put_word(0x34, BASE | RAM_BYTES as u32);
        self.start_program(program)
    }

    fn prepare(&mut self) {
        for (at, value) in [
            (0x20, 0x0D15_EA5E),
            (0x24, 1),
            (0x28, RAM_BYTES as u32),
            (0x2C, 3),
            (0xD0, 16 * 1024 * 1024),
            (0xF0, RAM_BYTES as u32),
            (0xF8, (CPU_HZ / 3) as u32),
            (0xFC, CPU_HZ as u32),
        ] {
            self.put_word(at, value);
        }
        self.cpu.msr = msr::FP | msr::IR | msr::DR | msr::RI | 0x1000;
        // Paired singles, quantized loads, the gather pipe.
        self.cpu.spr[920] = 0xE000_0000;
        self.cpu.spr[1008] = 0x8000_C000;
        self.cpu.gpr[1] = BASE | 0x0010_0000;
        // The console sets its time base by the clock.
        self.time_offset = u64::from(self.exi.clock) * (CPU_HZ / CYCLES_PER_TICK);
    }

    pub(crate) fn start_program(&mut self, program: &[u8]) -> Result<(), String> {
        for i in 0..18 {
            let at = word(program, i * 4) as usize;
            let to = word(program, 0x48 + i * 4) & 0x3FFF_FFFF;
            let bytes = word(program, 0x90 + i * 4) as usize;
            if bytes == 0 {
                continue;
            }
            let data = program
                .get(at..at + bytes)
                .ok_or("the program is cut short")?;
            if place_of(to) + bytes > self.ram.len() {
                return Err("the program does not fit into memory".into());
            }
            self.put_block(to, data);
        }
        self.cpu.pc = word(program, 0xE0);
        Ok(())
    }

    pub(crate) fn put_block(&mut self, at: u32, data: &[u8]) {
        if let Some(block) = self.ram_block(at, data.len()) {
            block.copy_from_slice(data);
        }
    }

    pub(crate) fn put_word(&mut self, at: u32, value: u32) {
        self.put_block(at, &value.to_be_bytes());
    }
}
