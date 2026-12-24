//! The Atari 2600: a processor, TIA, RIOT and a cartridge.
//!
//! The processor runs undisturbed until the end of the line in which the program begins a
//! vertical sync. TIA catches up when the program touches it.

use nostyra_cpu_6502::{Bus as CpuBus, Cpu};

use crate::cart2600::detect::{detect, Verdict};
use crate::cart2600::{Cart, Scheme};
use crate::controls2600::Controls;
use crate::idle_loop::IdleLoop;
use crate::palette;
use crate::riot::Timer;
use crate::tia::{Tia, LINE};

/// Colour clocks per processor clock.
const SPEED: i32 = 3;
/// A frame without a vertical sync ends after this many lines.
const MOST_LINES: i32 = 320;
/// The fewest lines that a television makes a picture of.
const FEWEST_LINES: i32 = 200;
/// More lines than this are for PAL.
const MOST_LINES_NTSC: i32 = 287;
/// Pictures of a game that are looked at before it starts, and how many frames it has to show
/// them: some games work for seconds before the first one.
const TRIAL: usize = 60;
const TRIAL_FRAMES: usize = 400;

pub const CPU_HZ_NTSC: f64 = 3_579_545.0 / 3.0;
pub const CPU_HZ_PAL: f64 = 3_546_894.0 / 3.0;

pub struct Console2600 {
    pub cpu: Cpu,
    pub bus: Bus,
    pub is_pal: bool,
    /// Lines in a frame, as the game makes them.
    pub lines: i32,
    /// Processor clocks that the last frame took.
    pub frame_clocks: i32,
    /// It ended with a vertical sync, not because it lasted too long.
    pub synced: bool,
}

pub struct Bus {
    pub ram: [u8; 0x80],
    pub cart: Cart,
    pub tia: Tia,
    pub timer: Timer,
    pub controls: Controls,
    /// The processor's deadline, and its clock when it stopped there.
    deadline: i32,
    pub clock: i32,
    pub idle: IdleLoop,
    /// The instruction that runs, for cartridges that watch the bus.
    pub running: u8,
    /// The byte after its opcode.
    operand: u8,
}

impl Console2600 {
    /// `None` if the kind of cartridge is not one this core knows.
    pub fn new(rom: &[u8], name: Option<&str>) -> Option<Self> {
        let (schemes, sure) = match detect(rom) {
            Verdict::Known(scheme) => (vec![scheme], true),
            Verdict::Guesses(schemes) => (schemes, false),
        };
        let (scheme, trial) = schemes
            .into_iter()
            .map(|scheme| (scheme, Self::with_scheme(rom, scheme).try_out()))
            .find(|(_, trial)| sure || trial.is_fine)?;
        let mut console = Self::with_scheme(rom, scheme);
        let has_long_frames = trial.lines.is_some_and(|lines| lines > MOST_LINES_NTSC);
        console.is_pal = has_long_frames || name.is_some_and(palette::is_pal_name);
        console.lines = trial
            .lines
            .unwrap_or(if console.is_pal { 312 } else { 262 });
        console.bus.tia.screen.set_palette(if console.is_pal {
            palette::pal()
        } else {
            palette::ntsc()
        });
        let (top, height) = if has_long_frames {
            (32, 274)
        } else {
            (25, 228)
        };
        console.bus.tia.screen.top = top;
        console.bus.tia.screen.height = height;
        Some(console)
    }

    pub fn with_scheme(rom: &[u8], scheme: Scheme) -> Self {
        let mut console = Self {
            cpu: Cpu::default(),
            bus: Bus {
                ram: [0; 0x80],
                cart: Cart::new(rom, scheme),
                tia: Tia::new(),
                timer: Timer::default(),
                controls: Controls::default(),
                deadline: 0,
                clock: 0,
                idle: IdleLoop::default(),
                running: 0,
                operand: 0,
            },
            is_pal: false,
            lines: 262,
            frame_clocks: 0,
            synced: false,
        };
        console.cpu.zero = 1;
        console.reset();
        console
    }

    /// Starts the program anew. The console has no button for that (its reset switch is one
    /// that programs look at), only the one for the power, but RAM and chips keep what they
    /// have here: programs set them up themselves, as they find anything there after power-on.
    pub fn reset(&mut self) {
        self.bus.cart.reset();
        self.bus.controls.forget();
        self.bus.idle.dirty = true;
        self.cpu.decimal = false;
        let clock = self.bus.clock;
        self.bus.clock = self.cpu.reset(&mut self.bus, clock);
    }

    /// Runs until the program begins the next picture.
    pub fn run_frame(&mut self, render: bool) {
        let bus = &mut self.bus;
        bus.tia.screen.render = render;
        bus.controls.begin_frame();
        bus.idle.dirty = true;
        bus.deadline = MOST_LINES * LINE / SPEED;
        let clock = bus.clock;
        bus.clock = self.cpu.run(bus, clock);
        self.synced = bus.tia.frame_over;
        self.frame_clocks = bus.finish_frame();
    }

    /// Plays without a picture to find out what the game is like.
    fn try_out(mut self) -> Trial {
        let mut lines = Vec::with_capacity(TRIAL);
        for _ in 0..TRIAL_FRAMES {
            self.run_frame(false);
            self.bus.tia.audio.take();
            // Before the first picture, and in between, frames end without a vertical sync.
            if self.synced {
                lines.push((self.frame_clocks * SPEED + LINE / 2) / LINE);
                if lines.len() == TRIAL {
                    break;
                }
            }
        }
        lines.sort_unstable();
        let usual = lines.get(lines.len() / 2).copied().unwrap_or(0);
        let steady = lines.iter().filter(|&&l| (l - usual).abs() <= 2).count();
        let is_picture = (FEWEST_LINES..MOST_LINES).contains(&usual);
        Trial {
            lines: is_picture.then_some(usual),
            is_fine: is_picture && steady > TRIAL / 2,
        }
    }
}

struct Trial {
    /// What most of the pictures have, if a television could show them.
    lines: Option<i32>,
    is_fine: bool,
}

impl Bus {
    fn finish_frame(&mut self) -> i32 {
        let time = self.tia.finish_frame(self.clock * SPEED);
        let clocks = time / SPEED;
        self.clock -= clocks;
        self.timer.rebase(clocks);
        self.controls.finish_frame(clocks);
        if let Some(dpc) = &mut self.cart.dpc {
            dpc.finish_frame(clocks);
        }
        clocks
    }

    #[inline(always)]
    fn write_tia(&mut self, register: u16, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        if register & 0x3F == 2 {
            return self.tia.next_line(clock * SPEED) / SPEED;
        }
        self.tia.write(register, value, clock * SPEED);
        if register & 0x3F <= 3 {
            self.write_sync(register & 0x3F, value, clock);
        }
        clock
    }

    #[cold]
    fn write_sync(&mut self, register: u16, value: u8, clock: i32) {
        if self.tia.frame_over {
            // Only ever sooner: programs that write in every line, or keep starting lines anew,
            // would put off the end for ever.
            self.deadline = self.deadline.min(self.tia.frame_end() / SPEED);
        }
        if register == 1 {
            self.controls.blank(value, clock);
        }
    }

    /// TIA drives only the upper two bits of the bus; the others keep what was there before.
    #[inline(always)]
    fn read_tia(&mut self, register: u16, left_over: u8, clock: i32) -> u8 {
        self.idle.dirty = true;
        let register = register & 0xF;
        let value = match register {
            0..=7 => self.tia.collision(register, clock * SPEED),
            8..=0xD => self.controls.input(register - 8, clock),
            _ => 0,
        };
        value & 0xC0 | left_over & 0x3F
    }

    fn read_riot(&mut self, address: u16, clock: i32) -> u8 {
        match address & 7 {
            4 | 6 => {
                self.idle.read_until(self.timer.changes_after(clock));
                self.timer.read(clock)
            }
            5 | 7 => {
                self.idle.dirty = true;
                u8::from(self.timer.flag(clock)) << 7
            }
            port => self.controls.port(port),
        }
    }

    fn write_riot(&mut self, address: u16, value: u8, clock: i32) {
        if address & 0x14 == 0x14 {
            self.timer.write(address, value, clock);
        } else if address & 4 == 0 {
            self.controls.write_port(address & 3, value);
        }
    }

    #[cold]
    fn code_elsewhere(&mut self, pc: u16) -> u32 {
        (0..3).fold(0, |code, i| {
            let address = pc.wrapping_add(i);
            let byte = if address & 0x1000 != 0 {
                self.cart.peek(address)
            } else if address & 0x280 == 0x80 {
                self.ram[usize::from(address & 0x7F)]
            } else {
                0
            };
            code | u32::from(byte) << (8 * i)
        })
    }

    /// The first byte on the bus after an access that the cartridge waited for.
    #[cold]
    fn show_next_byte(&mut self, pc: u16) {
        // A call or a return has just read the upper half of the address it goes to.
        let value = if matches!(self.running, 0x20 | 0x60) {
            (pc >> 8) as u8
        } else {
            self.cart.peek(pc)
        };
        self.cart.see(value);
    }
}

impl CpuBus for Bus {
    const DECIMAL: bool = true;

    #[inline(always)]
    fn deadline(&self) -> i32 {
        self.deadline
    }

    #[inline(always)]
    fn code(&mut self, pc: u16) -> u32 {
        if self.cart.watching {
            self.show_next_byte(pc);
        }
        let code = if pc & 0x1000 != 0 {
            self.cart.code(pc)
        } else {
            self.code_elsewhere(pc)
        };
        if self.cart.snoops {
            self.running = code as u8;
        }
        self.operand = (code >> 8) as u8;
        code
    }

    #[inline(always)]
    fn read(&mut self, address: u16, clock: i32) -> u8 {
        if address & 0x1000 != 0 {
            if let Some(dpc) = &mut self.cart.dpc {
                dpc.now = clock;
                self.idle.dirty = true;
            }
            return self.cart.read(address);
        }
        if self.cart.snoops {
            self.cart.snoop(address, None);
            self.idle.dirty = true;
        }
        if address & 0x80 == 0 {
            self.read_tia(address, (address >> 8) as u8, clock)
        } else if address & 0x200 == 0 {
            self.ram[usize::from(address & 0x7F)]
        } else {
            self.read_riot(address, clock)
        }
    }

    #[inline(always)]
    fn write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        if address & 0x1000 != 0 {
            if let Some(dpc) = &mut self.cart.dpc {
                dpc.now = clock;
            }
            self.cart.write(address, value);
            return clock;
        }
        if self.cart.snoops {
            self.cart.snoop(address, Some(value));
        }
        if address & 0x80 == 0 {
            return self.write_tia(address, value, clock);
        }
        if address & 0x200 == 0 {
            self.ram[usize::from(address & 0x7F)] = value;
        } else {
            self.write_riot(address, value, clock);
        }
        clock
    }

    #[inline(always)]
    fn read_zero_page(&mut self, address: u8, clock: i32) -> u8 {
        if address & 0x80 != 0 {
            return self.ram[usize::from(address & 0x7F)];
        }
        if self.cart.snoops {
            self.cart.snoop(address.into(), None);
        }
        // With an index, the address without it was read last.
        let left_over = if self.operand & 0x80 != 0 {
            self.ram[usize::from(self.operand & 0x7F)]
        } else {
            self.operand
        };
        self.read_tia(address.into(), left_over, clock)
    }

    #[inline(always)]
    fn write_zero_page(&mut self, address: u8, value: u8, clock: i32) -> i32 {
        if address & 0x80 != 0 {
            self.idle.dirty = true;
            self.ram[usize::from(address & 0x7F)] = value;
            return clock;
        }
        if self.cart.snoops {
            self.cart.snoop(address.into(), Some(value));
        }
        self.write_tia(address.into(), value, clock)
    }

    #[inline(always)]
    fn read_stack(&mut self, pointer: u8, clock: i32) -> u8 {
        if self.cart.snoops {
            self.cart.snoop(0x100 | u16::from(pointer), None);
        }
        if pointer & 0x80 != 0 {
            self.ram[usize::from(pointer & 0x7F)]
        } else {
            // The processor has read the byte after the opcode, though it needs none.
            self.read_tia(pointer.into(), self.operand, clock)
        }
    }

    /// WSYNC stops the processor only at the read after the second write.
    #[inline(always)]
    fn dummy_write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        if address & 0x10BF == 2 {
            clock
        } else {
            self.write(address, value, clock)
        }
    }

    /// Some games point the stack at TIA to write it with pushes.
    #[inline(always)]
    fn write_stack(&mut self, pointer: u8, value: u8, clock: i32) -> i32 {
        if self.cart.snoops {
            self.cart.snoop(0x100 | u16::from(pointer), Some(value));
        }
        if pointer & 0x80 != 0 {
            self.idle.dirty = true;
            self.ram[usize::from(pointer & 0x7F)] = value;
            clock
        } else {
            self.write_tia(pointer.into(), value, clock)
        }
    }

    #[inline(always)]
    fn jumped_back(&mut self, cpu: Cpu, clock: i32) -> i32 {
        self.idle.dirty |= std::mem::take(&mut self.cart.changed);
        self.idle.jumped_back(cpu, clock, self.deadline)
    }
}
