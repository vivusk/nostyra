//! What the sound processor reaches: its data memory, the registers of its devices, the
//! copies from and to main memory.

use nostyra_core_kit::state_fields;

use super::accelerator::Accelerator;
use super::core::{exception, Core};
use super::rom;
use crate::model::place_of;

/// Its devices, and the memories outside of it.
pub struct Bus<'a> {
    pub ram: &'a mut [u8],
    /// The GameCube's memory for sounds. A Wii has none: there they are in main memory.
    pub aram: &'a mut [u8],
    pub devices: &'a mut Devices,
}

/// Words between the two processors. The top bit says that the word is new.
#[derive(Clone, Copy, Default)]
pub struct Mailbox {
    pub high: u16,
    pub low: u16,
}

impl Mailbox {
    pub fn is_full(&self) -> bool {
        self.high & 0x8000 != 0
    }

    /// The reader took the lower half: the word is not new any more.
    pub fn take_low(&mut self) -> u16 {
        self.high &= 0x7FFF;
        self.low
    }
}

pub struct Devices {
    pub to_cpu: Mailbox,
    pub to_dsp: Mailbox,
    /// The program wants the main processor to look.
    pub interrupt: bool,
    /// Main memory changed.
    pub wrote: bool,
    pub accelerator: Accelerator,
    copy_control: u16,
    copy_to: u16,
    copy_main: [u16; 2],
    /// What the start-up program was told so far.
    pub boot: rom::Boot,
    pub filters: Box<[u16; rom::FILTER_WORDS]>,
    /// Codes, and entries of the built-in memory, that nobody knows.
    pub unknown: Vec<u16>,
}

state_fields!(Mailbox: high, low);
state_fields!(
    Devices: to_cpu, to_dsp, interrupt, accelerator, copy_control, copy_to, copy_main, boot
);

impl Default for Devices {
    fn default() -> Self {
        Self {
            to_cpu: Mailbox::default(),
            to_dsp: Mailbox::default(),
            interrupt: false,
            wrote: false,
            accelerator: Accelerator::default(),
            copy_control: 0,
            copy_to: 0,
            copy_main: [0; 2],
            boot: rom::Boot::default(),
            filters: rom::filters(),
            unknown: Vec::new(),
        }
    }
}

impl Devices {
    /// Remembers something that the processor does not know.
    pub fn note(&mut self, code: u16) {
        if self.unknown.len() < 100 && !self.unknown.contains(&code) {
            self.unknown.push(code);
        }
    }
}

/// Copies words from main memory; what lies outside of it reads as zero.
pub fn words_from(ram: &[u8], at: u32, out: &mut [u16]) {
    let at = place_of(at & 0x3FFF_FFFF);
    for (i, word) in out.iter_mut().enumerate() {
        let place = at + i * 2;
        *word = match ram.get(place..place + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => 0,
        };
    }
}

/// The memory that sounds come from.
fn sounds<'a>(ram: &'a mut [u8], aram: &'a mut [u8]) -> &'a mut [u8] {
    if aram.is_empty() {
        ram
    } else {
        aram
    }
}

impl Core {
    #[inline(always)]
    pub fn read(&mut self, bus: &mut Bus, at: u16) -> u16 {
        match at {
            0..=0x0FFF => self.data[at as usize],
            0x1000..=0x17FF => bus.devices.filters[at as usize - 0x1000],
            0xFF00.. => self.device_read(bus, at),
            _ => 0,
        }
    }

    #[inline(always)]
    pub fn write(&mut self, bus: &mut Bus, at: u16, value: u16) {
        self.changes += 1;
        match at {
            0..=0x0FFF => self.data[at as usize] = value,
            0xFF00.. => self.device_write(bus, at, value),
            _ => {}
        }
    }

    #[inline(never)]
    fn device_read(&mut self, bus: &mut Bus, at: u16) -> u16 {
        let devices = &mut *bus.devices;
        match at {
            0xFFFC => devices.to_cpu.high,
            0xFFFD => devices.to_cpu.low,
            0xFFFE => devices.to_dsp.high,
            0xFFFF => {
                self.changes += 1;
                devices.to_dsp.take_low()
            }
            // Copies are done at once: none is ever under way.
            0xFFC9 => devices.copy_control,
            0xFFCD => devices.copy_to,
            0xFFCE | 0xFFCF => devices.copy_main[at as usize - 0xFFCE],
            0xFFD3 => {
                self.changes += 1;
                let (word, ended) = devices.accelerator.read_raw(sounds(bus.ram, bus.aram));
                self.pending |= u32::from(ended) << exception::RAW_READ_END;
                word
            }
            0xFFDD => {
                self.changes += 1;
                let (sample, ended) = devices.accelerator.next_sample(sounds(bus.ram, bus.aram));
                self.pending |= u32::from(ended) << exception::SAMPLE_END;
                sample as u16
            }
            _ => devices.accelerator.register(at),
        }
    }

    #[inline(never)]
    fn device_write(&mut self, bus: &mut Bus, at: u16, value: u16) {
        let devices = &mut *bus.devices;
        match at {
            0xFFFB => devices.interrupt |= value & 1 != 0,
            0xFFFC => devices.to_cpu.high = value & 0x7FFF,
            0xFFFD => {
                devices.to_cpu.low = value;
                devices.to_cpu.high |= 0x8000;
            }
            0xFFC9 => devices.copy_control = value & 3,
            0xFFCB => self.copy(bus, value),
            0xFFCD => devices.copy_to = value,
            0xFFCE | 0xFFCF => devices.copy_main[at as usize - 0xFFCE] = value,
            0xFFD3 => {
                let memory = sounds(bus.ram, bus.aram);
                let ended = devices.accelerator.write_raw(memory, value);
                devices.wrote = true;
                self.pending |= u32::from(ended) << exception::RAW_WRITE_END;
            }
            _ => devices.accelerator.set_register(at, value),
        }
    }

    /// A copy between main memory and one of the processor's own memories.
    #[cold]
    #[inline(never)]
    fn copy(&mut self, bus: &mut Bus, bytes: u16) {
        let devices = &*bus.devices;
        let main = u32::from(devices.copy_main[0]) << 16 | u32::from(devices.copy_main[1]);
        let (from, words) = (devices.copy_to as usize, bytes as usize / 2);
        let memory = if devices.copy_control & 2 != 0 {
            &mut self.program[..]
        } else {
            &mut self.data[..]
        };
        let end = (from + words).min(memory.len());
        let Some(place) = memory.get_mut(from..end) else {
            return;
        };
        if devices.copy_control & 1 == 0 {
            words_from(bus.ram, main, place);
            if devices.copy_control & 2 != 0 {
                self.program_changed();
            }
            return;
        }
        bus.devices.wrote = true;
        let at = place_of(main & 0x3FFF_FFFF);
        if let Some(out) = bus.ram.get_mut(at..at + place.len() * 2) {
            for (bytes, word) in out.as_chunks_mut::<2>().0.iter_mut().zip(place) {
                *bytes = word.to_be_bytes();
            }
        }
    }
}
