//! What the Wii's start-up program leaves behind. After WiiBrew, "Memory map".

use std::io::Read;
use std::path::Path;

use super::partition::{partitions, Kind, Partition, Region};
use super::settings;
use super::Wii;
use crate::boot::word;
use crate::console::{Console, Event, CYCLES_PER_TICK};
use crate::cpu::msr;
use crate::disc::Disc;
use crate::model::{Model, MORE_AT, MORE_BYTES, RAM_BYTES};
use disc_image::dol_elf_executable::read_executable_kind;
use disc_image::NintendoDiscKind;

/// The title of programs that are none: one's own, in the letters "NOST".
const OWN_TITLE: u64 = 0x0001_0001_4E4F_5354;

const BASE: u32 = 0x8000_0000;
const MORE_BASE: u32 = BASE | MORE_AT;
/// The end of the second memory belongs to IOS: buffers for orders, then its own.
const LAST_FREE: u32 = MORE_BASE + 0x033E_0000;
const ORDERS_END: u32 = MORE_BASE + 0x0340_0000;

/// Starts a disc or a program for either console on the right one. `clock` is the time, in
/// seconds from the start of the year 2000; `wide` is a Wii's television of 16:9.
pub fn start(path: &Path, clock: Option<u32>, wide: bool) -> Result<Console, String> {
    let program = read_executable_kind(path).map_err(|e| e.to_string())?;
    let console = |model: Model| {
        let mut console = Console::of(model);
        console.exi.clock = clock.unwrap_or(console.exi.clock);
        console
    };
    let ending = path.extension().unwrap_or_default();
    if ending.eq_ignore_ascii_case("dol") {
        let mut data = Vec::new();
        let mut file = content_file_source::open(path).map_err(|e| e.to_string())?;
        file.read_to_end(&mut data).map_err(|e| e.to_string())?;
        if program == Some(NintendoDiscKind::Wii) {
            let mut console = console(Model::Wii);
            console.start_wii_program(&data)?;
            console.choose_television(wide);
            return Ok(console);
        }
        let mut console = console(Model::GameCube);
        console.start_dol(&data)?;
        return Ok(console);
    }
    let mut disc = Disc::open(path).map_err(|e| e.to_string())?;
    let mut head = [0; 0x62];
    disc.read(0, &mut head).map_err(|e| e.to_string())?;
    if head.starts_with(b"WBFS") {
        return Err(super::partition::ENCRYPTED.into());
    }
    let mut console = console(match Kind::of(&head) {
        Some(Kind::Wii) => Model::Wii,
        // What is neither has its own message.
        _ => Model::GameCube,
    });
    console.start_disc(disc)?;
    console.choose_television(wide);
    Ok(console)
}

impl Console {
    fn choose_television(&mut self, wide: bool) {
        if let Some(wii) = &mut self.wii {
            settings::set_wide(&mut wii.ios.nand, wide);
        }
    }

    /// Whether the picture is for a television of 16:9.
    pub fn is_wide(&self) -> bool {
        let wii = self.wii.as_ref();
        wii.is_some_and(|wii| settings::is_wide(&wii.ios.nand))
    }

    /// A program without a disc, on the last IOS that programs of one's own like.
    fn start_wii_program(&mut self, program: &[u8]) -> Result<(), String> {
        self.prepare_wii(58);
        self.put_word(0x34, BASE | RAM_BYTES as u32);
        self.put_word(0x3110, BASE | RAM_BYTES as u32);
        self.start_program(program)?;
        self.put_ios(Region::default(), Vec::new(), None, OWN_TITLE);
        Ok(())
    }

    /// The other processor with its files, and the partition that is open.
    fn put_ios(
        &mut self,
        region: Region,
        partitions: Vec<Partition>,
        chosen: Option<usize>,
        title: u64,
    ) {
        let mut wii = Wii::default();
        settings::fill(&mut wii.ios.nand, region);
        super::messages::fill(&mut wii.ios.nand);
        wii.ios.title = title;
        wii.ios.partitions = partitions;
        if let Some(number) = chosen {
            wii.ios.drive.chosen.there = true;
            wii.ios.drive.chosen.number = number as u32;
        }
        wii.ios.make_folders();
        self.wii = Some(Box::new(wii));
        self.schedule(Event::Radio, 1);
    }

    pub(crate) fn start_wii_disc(&mut self, mut disc: Disc) -> Result<(), String> {
        let mut front = [0; 0x62];
        disc.read(0, &mut front).map_err(|e| e.to_string())?;
        let found = partitions(&mut disc, &front)?;
        let number = found
            .iter()
            .position(|partition| partition.kind == 0)
            .ok_or("There is no game on this disc.")?;
        let game = &found[number];
        let read = |disc: &mut Disc, at: u32, bytes: usize| {
            let mut data = vec![0; bytes];
            game.read(disc, u64::from(at) << 2, &mut data)?;
            Ok::<_, String>(data)
        };
        let head = read(&mut disc, 0, 0x2440)?;
        if Kind::of(&head) != Some(Kind::Wii) {
            return Err("damaged partition".into());
        }
        // Places on these discs are counted in words.
        let program_at = word(&head, 0x420);
        let files_at = word(&head, 0x424);
        let sizes = [word(&head, 0x428), word(&head, 0x42C)];
        let [files_bytes, files_max] = sizes.map(|size| size.saturating_mul(4));
        if files_max as usize > RAM_BYTES / 2 || files_bytes > files_max {
            return Err("damaged list of files".into());
        }
        let layout = read(&mut disc, program_at, 0x100)?;
        let program = read(&mut disc, program_at, crate::boot::program_bytes(&layout)?)?;
        let files = read(&mut disc, files_at, files_bytes as usize)?;

        let region = Region::of(&mut disc);
        let (title, system) = (game.title(), game.system());
        self.prepare_wii(system);
        self.game.copy_from_slice(&head[..8]);
        self.start_program(&program)?;
        let files_to = (RAM_BYTES as u32 - files_max) & !31;
        self.put_block(files_to, &files);
        let info_to = files_to - 0x2000;
        self.put_block(info_to, &head[0x440..0x2440]);
        self.put_block(0, &head[..0x20]);
        self.put_block(0x3180, &head[..4]);
        for (at, value) in [
            (0x34, BASE | info_to),
            (0x38, BASE | files_to),
            (0x3C, files_max),
            (0xF4, BASE | info_to),
            (0x3110, BASE | info_to),
            (0x3194, 0),
            (0x3198, (game.at >> 2) as u32),
        ] {
            self.put_word(at, value);
        }
        if region == Region::Japan {
            self.hw.set(0x206E, self.hw.get(0x206E) | 2);
        }
        if region == Region::Europe {
            self.put_word(0xCC, 1);
        }
        // The start-up program opened the game's partition.
        self.put_ios(region, found, Some(number), title);
        self.disc = Some(disc);
        Ok(())
    }

    /// Everything that is the same for each program, on `IOS<system>`.
    fn prepare_wii(&mut self, system: u32) {
        let hz = Model::Wii.hz();
        let system = system << 16 | 0xFFFF;
        // The cable takes whole pictures, 480p.
        self.hw.set(0x206E, 1);
        for (at, value) in [
            (0x20, 0x0D15_EA5E),
            (0x24, 1),
            (0x28, RAM_BYTES as u32),
            (0x2C, 0x23),
            (0xEC, BASE | RAM_BYTES as u32),
            (0xF0, RAM_BYTES as u32),
            (0xF8, (hz / 3) as u32),
            (0xFC, hz as u32),
            (0x3100, RAM_BYTES as u32),
            (0x3104, RAM_BYTES as u32),
            (0x3108, BASE | RAM_BYTES as u32),
            (0x3118, MORE_BYTES as u32),
            (0x311C, MORE_BYTES as u32),
            (0x3120, ORDERS_END),
            (0x3124, MORE_BASE | 0x800),
            (0x3128, LAST_FREE),
            (0x3130, LAST_FREE),
            (0x3134, ORDERS_END),
            (0x3138, 0x11),
            (0x3140, system),
            (0x3188, system),
            (0x3148, ORDERS_END),
            (0x314C, ORDERS_END + 0x2_0000),
        ] {
            self.put_word(at, value);
        }
        self.put_block(0x3184, &[0x80]);
        self.put_block(0x319C, &[0x80]);
        self.put_block(0x315C, &[0x80]);
        self.cpu.msr = msr::FP | msr::IR | msr::DR | msr::RI | 0x1000;
        // Paired singles, quantized loads, the gather pipe; the second memory's windows.
        self.cpu.spr[920] = 0xE000_0000;
        self.cpu.spr[1008] = 0x8000_C000;
        self.cpu.spr[1011] = 0x8200_0000;
        self.cpu.gpr[1] = BASE | 0x0010_0000;
        self.time_offset = u64::from(self.exi.clock) * (hz / CYCLES_PER_TICK);
    }
}
