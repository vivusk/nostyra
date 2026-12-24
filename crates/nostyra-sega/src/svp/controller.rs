//! What is around the signal processor: memory, and the registers through which it gets there.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

/// Bits of the status: who has written a message that the other side has not noticed yet.
pub const FROM_CHIP: u16 = 1;
pub const FROM_CONSOLE: u16 = 2;

const MEMORY: usize = 0x1_0000;
/// The start of the program is memory, too.
const PROGRAM_RAM: usize = 0x400;

/// The registers' numbers among the external ones.
pub const STATUS: usize = 0;
pub const MESSAGE: usize = 3;
pub const CONTROL: usize = 6;
pub const LOW: usize = 7;
const PORTS: usize = 5;

/// Bits of the processor's status that turn two registers into ports, too.
pub const ALL_PORTS: u16 = 0x60;

/// Everything that a program can change by reading alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// For each port the address in the low 16 bits and the mode above, for reading and for
    /// writing.
    reading: [u32; PORTS],
    writing: [u32; PORTS],
    /// What was last written to the control register or used by a port.
    control: u32,
    /// The control register expects the second of its two words.
    second: bool,
    /// Both words are there: the next empty access says which port they are for.
    ready: bool,
}

state_fields!(Ports: reading, writing, control, second, ready);

pub struct Controller {
    rom: Vec<u16>,
    /// What the processor executes: 1 Ki words of memory, then the start of the ROM.
    pub program: Box<[u16; 0x1_0000]>,
    pub memory: Box<[u16; MEMORY]>,
    pub message: u16,
    pub flags: u16,
    pub ports: Ports,
    /// Something was written since the processor last cleared this.
    pub changed: bool,
}

impl StateItem for Controller {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("message", &mut self.message);
        codec.field("flags", &mut self.flags);
        codec.field("ports", &mut self.ports);
        codec.field("memory", &mut *self.memory);
        for word in &mut self.program[..PROGRAM_RAM] {
            codec.field("program", word);
        }
    }
}

impl Controller {
    pub fn new(rom: &[u8]) -> Self {
        let rom: Vec<u16> = (rom.as_chunks::<2>().0.iter())
            .map(|&word| u16::from_be_bytes(word))
            .collect();
        let mut program = Box::new([0; 0x1_0000]);
        for (to, &from) in program.iter_mut().zip(&rom).skip(PROGRAM_RAM) {
            *to = from;
        }
        Self {
            rom,
            program,
            memory: Box::new([0; MEMORY]),
            message: 0xFFFF,
            flags: 0,
            ports: Ports {
                reading: [0; PORTS],
                writing: [0; PORTS],
                control: 0,
                second: false,
                ready: false,
            },
            changed: false,
        }
    }

    pub fn reset(&mut self) {
        let Self { rom, memory, .. } = std::mem::replace(self, Self::new(&[]));
        self.program[PROGRAM_RAM..]
            .iter_mut()
            .zip(rom.iter().skip(PROGRAM_RAM))
            .for_each(|(to, &from)| *to = from);
        (self.rom, self.memory) = (rom, memory);
    }

    /// The status for one side; reading it takes the flag of the other's message back.
    pub fn take_flag(&mut self, flag: u16) -> u16 {
        let flags = self.flags;
        self.flags &= !flag;
        self.changed |= flags & flag != 0;
        flags
    }

    /// `empty`: the value goes nowhere.
    pub fn read(&mut self, register: usize, status: u16, empty: bool) -> u16 {
        if register == CONTROL {
            return self.read_control();
        }
        if register >= PORTS {
            return 0xFFFF;
        }
        if empty && self.ports.ready {
            self.ports.ready = false;
            self.ports.reading[register] = self.ports.control;
            return 0;
        }
        if status & ALL_PORTS == 0 {
            match register {
                STATUS => return self.take_flag(FROM_CONSOLE),
                MESSAGE => return self.message,
                _ => {}
            }
        }
        let port = &mut self.ports.reading[register];
        let at = address(*port);
        *port = advanced(*port);
        self.ports.control = *port;
        match at >> 16 {
            0..0x10 => self.rom.get(at).copied().unwrap_or(0xFFFF),
            0x18 => self.memory[at & 0xFFFF],
            0x1C if at & 0x8000 != 0 => self.program[at % PROGRAM_RAM],
            _ => 0xFFFF,
        }
    }

    /// `empty`: the value comes from nowhere.
    pub fn write(&mut self, register: usize, value: u16, status: u16, empty: bool) {
        if register == CONTROL {
            return self.write_control(value);
        }
        if register >= PORTS {
            return;
        }
        if empty && self.ports.ready {
            self.ports.ready = false;
            self.ports.writing[register] = self.ports.control;
            return;
        }
        if status & ALL_PORTS == 0 && matches!(register, STATUS | MESSAGE) {
            if register == MESSAGE {
                self.message = value;
                self.flags |= FROM_CHIP;
                self.changed = true;
            }
            return;
        }
        let port = &mut self.ports.writing[register];
        let (at, some_dots) = (address(*port), *port & 0x400_0000 != 0);
        *port = advanced(*port);
        self.ports.control = *port;
        let cell = match at >> 16 {
            0x18 => &mut self.memory[at & 0xFFFF],
            0x1C if at & 0x8000 != 0 => &mut self.program[at % PROGRAM_RAM],
            _ => return,
        };
        let keep = if some_dots { empty_dots(value) } else { 0 };
        let new = *cell & keep | value;
        self.changed |= *cell != new;
        *cell = new;
    }

    fn read_control(&mut self) -> u16 {
        let address = self.ports.control as u16;
        // Reading in place of writing the second word keeps the mode there is.
        self.ports.ready = self.ports.second;
        self.ports.second = !self.ports.second;
        if self.ports.second {
            address
        } else {
            address.rotate_left(4)
        }
    }

    fn write_control(&mut self, value: u16) {
        let ports = &mut self.ports;
        if ports.second {
            ports.control = ports.control & 0xFFFF | u32::from(value) << 16;
        } else {
            ports.control = ports.control & 0xFFFF_0000 | u32::from(value);
        }
        ports.ready = ports.second;
        ports.second = !ports.second;
    }

    pub fn forget_control(&mut self) {
        self.ports.second = false;
        self.ports.ready = false;
    }
}

/// The 21 bits of a port's address.
fn address(port: u32) -> usize {
    (port & 0x1F_FFFF) as usize
}

/// A port after an access.
fn advanced(port: u32) -> u32 {
    let step = if port & 0x4000_0000 != 0 {
        // The two words of a tile's row, then the same row two tiles on.
        if port & 1 == 0 {
            1
        } else {
            31
        }
    } else {
        let step = [0, 1, 2, 4, 8, 16, 32, 128][(port >> 27 & 7) as usize];
        if port & 0x8000_0000 != 0 {
            -step
        } else {
            step
        }
    };
    port & !0x1F_FFFF | port.wrapping_add_signed(step) & 0x1F_FFFF
}

/// All bits of each group of four that is zero.
fn empty_dots(value: u16) -> u16 {
    let any = (value | value >> 1 | value >> 2 | value >> 3) & 0x1111;
    !(any * 0xF)
}
