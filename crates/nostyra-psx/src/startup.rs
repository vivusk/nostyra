//! Switching the console on: which game, which BIOS, and from where.

use std::io::Read;
use std::path::Path;

use disc_image::playstation_disc_id::DiscRegion;

use crate::console::Console;
use crate::cpu::{cop0, status, Cpu};
use crate::disc::Discs;
use crate::memory::{zeroed, ROM};

/// Names of BIOS files, without their ending: the first is for Japan, then America and
/// Europe.
const BIOS_FILES: [&str; 3] = ["scph5500", "scph5501", "scph5502"];

/// A BIOS from a file.
pub struct Rom {
    /// A hash of its content. Never 0, which stands for the built-in one.
    pub id: u64,
    pub data: Box<[u8; ROM]>,
}

impl Rom {
    fn new(content: &[u8]) -> Option<Self> {
        if content.len() != ROM {
            return None;
        }
        let mut data = zeroed();
        data.copy_from_slice(content);
        let id = content
            .iter()
            .fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
            });
        Some(Self {
            id: id.max(1),
            data,
        })
    }
}

impl Console {
    /// Opens a game: discs, or a single program.
    pub fn open(
        path: &Path,
        firmware: &dyn Fn(&str) -> Option<Vec<u8>>,
        wants_rom: bool,
    ) -> Result<Self, String> {
        let program = read_program(path)?;
        let discs = if program.is_empty() {
            Discs::open(path)?
        } else {
            Discs::default()
        };
        let region = match discs.current().and_then(|disc| disc.region) {
            Some(DiscRegion::Japan) => 0,
            Some(DiscRegion::Europe) => 2,
            _ => 1,
        };
        let mut console = Self::new(region == 2);
        console.region = region;
        console.program = program;
        console.discs = discs;
        // The others are for states that were made with them.
        console.roms = BIOS_FILES
            .iter()
            .filter_map(|name| Rom::new(&firmware(&[name, "bin"].join("."))?))
            .collect();
        if wants_rom {
            let name = [BIOS_FILES[usize::from(region)], "bin"].join(".");
            match firmware(&name).and_then(|content| Rom::new(&content)) {
                Some(rom) => console.bios_id = rom.id,
                None => {
                    console.message = Some(format!(
                        "There is no usable {name} in the system folder. The built-in BIOS is used."
                    ));
                }
            }
        }
        console.power_on()?;
        Ok(console)
    }

    /// Starts from the beginning, with what is in the drive and in the ports now.
    pub fn reset(&mut self) {
        let mut fresh = Self::new(self.region == 2);
        // The frontend knows where memory and cards are: they stay there.
        self.memory.ram.copy_from_slice(&fresh.memory.ram[..]);
        std::mem::swap(&mut self.memory.ram, &mut fresh.memory.ram);
        for (old, new) in self.ports.iter_mut().zip(&mut fresh.ports) {
            std::mem::swap(&mut old.card.data, &mut new.card.data);
        }
        let (kind, adaptors) = self.plugged;
        fresh.plug(kind, adaptors);
        fresh.region = self.region;
        fresh.has_own_bios = self.has_own_bios;
        fresh.is_plain = self.is_plain;
        fresh.is_audible = self.is_audible;
        fresh.bios_id = self.bios_id;
        fresh.program = std::mem::take(&mut self.program);
        fresh.discs = std::mem::take(&mut self.discs);
        fresh.roms = std::mem::take(&mut self.roms);
        fresh.picture = std::mem::take(&mut self.picture);
        fresh.view = self.view;
        fresh.audio = std::mem::take(&mut self.audio);
        fresh.printed = self.printed.take();
        *self = fresh;
        if let Err(reason) = self.power_on() {
            self.message = Some(reason);
        }
    }

    /// The first moments of a new console.
    fn power_on(&mut self) -> Result<(), String> {
        self.cdrom = crate::cdrom::Cdrom::new(self.discs.count() > 0);
        if self.bios_id != 0 {
            self.use_bios(self.bios_id);
            self.memory.ram.fill(0);
            self.cpu = Cpu::new();
            self.cpu.cop0[cop0::STATUS] = status::BOOT_VECTORS;
            self.cpu.pc = 0xBFC0_0000;
            self.code.forget_all();
        } else if self.program.is_empty() {
            self.start_disc()?;
        } else {
            let program = std::mem::take(&mut self.program);
            let is_fine = self.start_program(&program);
            self.program = program;
            if !is_fine {
                return Err("The file is not a program for this console.".into());
            }
        }
        self.schedule();
        Ok(())
    }

    /// Puts a BIOS in its place. False if its file is missing.
    pub(crate) fn use_bios(&mut self, id: u64) -> bool {
        if id == 0 {
            self.memory.rom.fill(0);
        } else if let Some(rom) = self.roms.iter().find(|rom| rom.id == id) {
            self.memory.rom.copy_from_slice(&rom.data[..]);
        } else {
            return false;
        }
        self.bios_id = id;
        self.has_own_bios = id == 0;
        self.code.forget_all();
        true
    }
}

/// The content of a file that is a program; empty for any other.
fn read_program(path: &Path) -> Result<Vec<u8>, String> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = content_file_source::open(path)?;
        let mut content = Vec::new();
        file.by_ref().take(8).read_to_end(&mut content)?;
        if content != b"PS-X EXE" {
            return Ok(Vec::new());
        }
        // Larger ones do not fit into memory.
        file.take(0x20_0800).read_to_end(&mut content)?;
        Ok(content)
    };
    read().map_err(|error| error.to_string())
}
