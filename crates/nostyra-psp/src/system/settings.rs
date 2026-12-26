//! Small things that programs set and ask for, and some that no console here has: batteries
//! that run down, a microphone, a remote control. The answers are those of PPSSPP.

use super::threads::result;
use super::{errors, object, wait};
use crate::console::Console;
use crate::ge::Ge;

/// The places in `Kernel::settings`.
mod place {
    pub const PAD_CYCLE: usize = 0;
    pub const PAD_MODE: usize = 1;
    pub const IDLE: usize = 2;
    pub const VERSION: usize = 4;
    /// Added to the lines of the screen so far.
    pub const LINES: usize = 5;
    pub const LANGUAGE: usize = 6;
    pub const BUTTONS: usize = 7;
}

pub const FIRST: [u32; 8] = [0, 0, u32::MAX, u32::MAX, 0, 0, 1, 1];

fn write_if(c: &mut Console, argument: usize, value: u32) {
    let to = c.a(argument);
    if to != 0 {
        c.write_word(to, value);
    }
}

/// Sets something, and returns what it was.
fn replace(c: &mut Console, place: usize) -> u32 {
    let value = c.a(0);
    std::mem::replace(&mut c.kernel.settings[place], value)
}

// The pad.

pub fn set_pad_cycle(c: &mut Console) -> u32 {
    match c.a(0) {
        0 | 5555..=20_000 => replace(c, place::PAD_CYCLE),
        _ => errors::ILLEGAL_DATE,
    }
}

pub fn pad_cycle(c: &mut Console) -> u32 {
    write_if(c, 0, c.kernel.settings[place::PAD_CYCLE]);
    0
}

pub fn set_pad_mode(c: &mut Console) -> u32 {
    match c.a(0) {
        0 | 1 => replace(c, place::PAD_MODE),
        _ => errors::ILLEGAL_MODE_VALUE,
    }
}

pub fn pad_mode(c: &mut Console) -> u32 {
    write_if(c, 0, c.kernel.settings[place::PAD_MODE]);
    0
}

pub fn set_idle(c: &mut Console) -> u32 {
    let limits = [c.a(0), c.a(1)];
    if limits
        .iter()
        .any(|limit| !(-1..=128).contains(&(*limit as i32)))
    {
        return errors::ILLEGAL_DATE;
    }
    c.kernel.settings[place::IDLE..place::IDLE + 2].copy_from_slice(&limits);
    0
}

pub fn idle(c: &mut Console) -> u32 {
    write_if(c, 0, c.kernel.settings[place::IDLE]);
    write_if(c, 1, c.kernel.settings[place::IDLE + 1]);
    0
}

// The screen.

pub fn add_lines(c: &mut Console) -> u32 {
    if (c.a(0) as i32) < 0 {
        return errors::ILLEGAL_DATE;
    }
    let now = super::graphics::count_lines(c);
    let lines = &mut c.kernel.settings[place::LINES];
    *lines = lines.wrapping_add(c.cpu.argument(0).wrapping_sub(now));
    0
}

pub fn lines(c: &Console) -> u32 {
    c.kernel.settings[place::LINES]
}

pub fn screen_mode(c: &mut Console) -> u32 {
    for (i, value) in [0, 480, 272].into_iter().enumerate() {
        write_if(c, i, value);
    }
    0
}

pub fn brightness(c: &mut Console) -> u32 {
    write_if(c, 0, 0x54);
    write_if(c, 1, 0);
    0
}

pub fn write_zero(c: &mut Console) -> u32 {
    write_if(c, 0, 0);
    0
}

pub fn is_seen(c: &mut Console) -> u32 {
    (c.kernel.frame[0] != 0).into()
}

// The system.

pub fn set_language(c: &mut Console) -> u32 {
    let values = [c.a(0), c.a(1)];
    c.kernel.settings[place::LANGUAGE..=place::BUTTONS].copy_from_slice(&values);
    0
}

pub fn language(c: &mut Console) -> u32 {
    write_if(c, 0, c.kernel.settings[place::LANGUAGE]);
    write_if(c, 1, c.kernel.settings[place::BUTTONS]);
    0
}

/// The battery is not charging, and full.
pub fn battery_icon(c: &mut Console) -> u32 {
    write_if(c, 0, 0);
    write_if(c, 1, 3);
    0
}

pub fn set_version(c: &mut Console) -> u32 {
    c.kernel.settings[place::VERSION] = c.a(0);
    0
}

pub fn version(c: &mut Console) -> u32 {
    c.kernel.settings[place::VERSION]
}

pub fn are_interrupts_on(c: &mut Console) -> u32 {
    let number = c.thread(0).filter(|_| !c.kernel.in_interrupt);
    number
        .is_some_and(|number| !c.kernel.threads[number].is_uninterrupted)
        .into()
}

/// Whether they were off, from what turning them off has returned.
pub fn were_interrupts_off(c: &mut Console) -> u32 {
    (c.a(0) == 0).into()
}

pub fn cancel_event_flag(c: &mut Console) -> u32 {
    let (uid, bits, to) = (c.a(0), c.a(1), c.a(2));
    let Some(flag) = c.kernel.object(object::EVENT_FLAG, uid) else {
        return errors::UNKNOWN_EVENT_FLAG;
    };
    flag.values[1] = bits;
    c.cancel_waits(wait::EVENT_FLAG, uid, to);
    0
}

// Modules: there is only the program.

pub fn list_modules(c: &mut Console) -> u32 {
    if c.a(1) >= 4 {
        write_if(c, 0, super::utility::PROGRAM);
    }
    write_if(c, 2, 1);
    0
}

pub fn module_at(c: &mut Console) -> u32 {
    let [start, size, _] = c.kernel.program;
    if (c.a(0) & 0x3FFF_FFFF).wrapping_sub(start) < size {
        super::utility::PROGRAM
    } else {
        errors::UNKNOWN_MODULE
    }
}

pub fn module_info(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    if uid != super::utility::PROGRAM {
        return errors::UNKNOWN_MODULE;
    }
    let [start, size, entry] = c.kernel.program;
    let mut words = [0; 17];
    words[0] = 1;
    words[1] = start;
    words[5] = size;
    words[9..13].copy_from_slice(&[entry, c.kernel.gp, start, size]);
    // Version 1.1.
    words[15] = 0x0101_0000;
    let name = c.kernel.program_name;
    c.write_words(to.wrapping_add(4), &words[..16]);
    c.write_bytes(to.wrapping_add(68), &name[..28]);
    0
}

pub fn module_gp(c: &mut Console) -> u32 {
    c.kernel.gp
}

// Memory: blocks with other functions around them.

pub fn allocate_block(c: &mut Console) -> u32 {
    let (name, how, size) = (c.a(0), c.a(1), c.a(2));
    result((|| {
        if name == 0 {
            return Err(errors::ERROR);
        }
        if how > 1 {
            return Err(errors::ILLEGAL_CHUNK);
        }
        let start = c.allocate(size, how == 1, 256);
        let start = start.ok_or(errors::ILLEGAL_SIZE)?;
        c.block_at(start).ok_or(errors::ILLEGAL_SIZE)
    })())
}

pub fn block_address(c: &mut Console) -> u32 {
    let address = super::blocks::address(c);
    if address != 0 {
        write_if(c, 1, address);
    }
    0
}

// The graphics engine.

const CONTEXT: usize = 512;

pub fn save_context(c: &mut Console) -> u32 {
    let mut words = [0_u32; CONTEXT];
    for (to, from) in words.iter_mut().zip(c.bus.ge.context()) {
        *to = from;
    }
    c.write_words(c.a(0), &words);
    0
}

pub fn restore_context(c: &mut Console) -> u32 {
    let bytes = c.read_bytes(c.a(0), 4 * CONTEXT);
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect();
    c.bus.ge.set_context(&words);
    0
}

/// One of the matrices: bones, world, view, projection and texture.
pub fn matrix(c: &mut Console) -> u32 {
    let (which, to) = (c.a(0), c.a(1));
    let state = &c.bus.ge.state;
    let numbers: &[f32] = match which {
        0..=7 => &state.bones[which as usize],
        8 => &state.world,
        9 => &state.view,
        10 => &state.projection,
        11 => &state.texture,
        _ => return errors::ILLEGAL_INDEX,
    };
    let words: Vec<u32> = numbers.iter().map(|number| number.to_bits() >> 8).collect();
    c.write_words(to, &words);
    0
}

impl Ge {
    /// Everything that a program can set, without the palette.
    fn context(&self) -> impl Iterator<Item = u32> + '_ {
        let state = &self.state;
        let numbers = state.world.iter().chain(&state.view);
        let numbers = numbers.chain(&state.projection).chain(&state.texture);
        let numbers = numbers.chain(state.bones.iter().flatten());
        let registers = state.regs.iter().copied().chain(self.cursors());
        registers.chain(numbers.map(|number| number.to_bits()))
    }

    fn set_context(&mut self, words: &[u32]) {
        let mut words = words.iter().copied();
        let state = &mut self.state;
        for (register, word) in state.regs.iter_mut().zip(&mut words) {
            *register = word & 0xFF_FFFF;
        }
        let cursors = [words.next().unwrap_or(0), words.next().unwrap_or(0)];
        let numbers = state.world.iter_mut().chain(&mut state.view);
        let numbers = numbers.chain(&mut state.projection);
        let numbers = numbers.chain(&mut state.texture);
        let numbers = numbers.chain(state.bones.iter_mut().flatten());
        for (number, word) in numbers.zip(&mut words) {
            *number = f32::from_bits(word & !0xFF);
        }
        self.set_cursors(cursors);
    }
}
