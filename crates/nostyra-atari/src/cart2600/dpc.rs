//! The chip in Pitfall II: eight pointers that fetch graphics, a random number and music.
//!
//! From US patent 4,644,495 and Kevin Horton's description of the chip, but for what is noted.

/// How fast the chip's own oscillator runs the music, against the processor's clock. Its pitch
/// differs from one cartridge to the next; 20 kHz is what people who write music for the chip
/// reckon with.
const MUSIC_HZ: i64 = 20_000;
const CPU_HZ: i64 = 1_193_182;

/// The level for each combination of the three voices.
const LEVELS: [u8; 8] = [0, 4, 5, 9, 6, 10, 11, 15];

const GRAPHICS: usize = 0x800;

#[derive(Clone, Copy, Default)]
pub struct Fetcher {
    pub top: u8,
    pub bottom: u8,
    pub counter: u16,
    /// The counter is between bottom and top.
    pub flag: bool,
    /// Counts with the oscillator instead of with reads (the last three only).
    pub music: bool,
}

pub struct Dpc {
    /// Backwards in the file: the pointers count down.
    graphics: [u8; GRAPHICS],
    pub fetchers: [Fetcher; 8],
    pub random: u8,
    /// Processor clock up to which the music counted, and what was left over.
    pub clock: i32,
    pub rest: i64,
    /// Clock of the access that is going on, or the last known one: nobody tells the chip the
    /// time when the program itself is fetched from its registers.
    pub now: i32,
}

impl Dpc {
    pub fn new(rom: &[u8]) -> Self {
        let mut graphics = [0; GRAPHICS];
        graphics.copy_from_slice(&rom[0x2000..0x2000 + GRAPHICS]);
        Self {
            graphics,
            fetchers: Default::default(),
            random: 1,
            clock: 0,
            rest: 0,
            now: 0,
        }
    }

    /// Lets the oscillator run up to a clock.
    fn run_to(&mut self, clock: i32) {
        let passed = i64::from((clock - self.clock).max(0));
        self.clock = self.clock.max(clock);
        self.rest += passed * MUSIC_HZ;
        let ticks = self.rest / CPU_HZ;
        self.rest %= CPU_HZ;
        if ticks == 0 {
            return;
        }
        for fetcher in self.fetchers[5..].iter_mut().filter(|f| f.music) {
            // Only the lower half counts, from top down to 0.
            let around = i64::from(fetcher.top) + 1;
            let low = i64::from(fetcher.counter & 0xFF);
            let new = (low - ticks).rem_euclid(around) as u16;
            fetcher.counter = fetcher.counter & 0x700 | new;
            fetcher.flag = fetcher.top != 0
                && if new <= fetcher.bottom.into() {
                    false
                } else {
                    new <= fetcher.top.into()
                };
        }
    }

    /// Happens with every access that the chip notices. The patent says with every one at all,
    /// Horton with every read of the number. Which ones do here was found by watching the
    /// numbers that a test program gets in Stella; only the eel's flashing depends on it.
    pub fn step_random(&mut self) {
        let r = self.random;
        let bit = !(r >> 7 ^ r >> 5 ^ r >> 4 ^ r >> 3) & 1;
        self.random = r << 1 | bit;
    }

    pub fn touch(&mut self, address: u16, value: Option<u8>) -> u8 {
        self.step_random();
        let index = usize::from(address & 7);
        let function = address >> 3 & 7;
        if address < 0x40 {
            return self.read(index, function);
        }
        if let Some(value) = value {
            self.write(index, function, value);
        }
        0
    }

    fn read(&mut self, index: usize, function: u16) -> u8 {
        if function == 0 {
            if index < 4 {
                return self.random;
            }
            self.run_to(self.now);
            let voices = (0..3).fold(0, |voices, i| {
                let fetcher = &self.fetchers[5 + i];
                voices | usize::from(fetcher.music && fetcher.flag) << i
            });
            return LEVELS[voices];
        }
        let fetcher = &mut self.fetchers[index];
        let low = fetcher.counter as u8;
        if low == fetcher.top {
            fetcher.flag = true;
        } else if low == fetcher.bottom {
            fetcher.flag = false;
        }
        let byte = self.graphics[GRAPHICS - 1 - usize::from(fetcher.counter)];
        let mask = if fetcher.flag { 0xFF } else { 0 };
        let result = match function {
            1 => byte,
            2 => byte & mask,
            3 => (byte & mask).rotate_left(4),
            4 => (byte & mask).reverse_bits(),
            5 => (byte & mask).rotate_right(1),
            6 => (byte & mask).rotate_left(1),
            _ => mask,
        };
        if index < 5 || !fetcher.music {
            fetcher.counter = (fetcher.counter.wrapping_sub(1)) & 0x7FF;
        }
        result
    }

    fn write(&mut self, index: usize, function: u16, value: u8) {
        self.run_to(self.now);
        let fetcher = &mut self.fetchers[index];
        match function {
            0 => {
                fetcher.top = value;
                fetcher.flag = false;
            }
            1 => fetcher.bottom = value,
            2 => fetcher.counter = fetcher.counter & 0x700 | u16::from(value),
            3 => {
                fetcher.counter = u16::from(value & 7) << 8 | fetcher.counter & 0xFF;
                if index >= 5 {
                    fetcher.music = value & 0x10 != 0;
                }
            }
            6 => self.random = 1,
            _ => {}
        }
    }

    /// The music catches up, so that the time it is behind never adds up over frames in which
    /// the program leaves the chip alone.
    pub fn finish_frame(&mut self, clocks: i32) {
        self.run_to(clocks);
        self.clock -= clocks;
        self.now = 0;
    }

    /// Brings what a damaged state may hold into range.
    pub fn repair(&mut self) {
        for fetcher in &mut self.fetchers {
            fetcher.counter &= 0x7FF;
        }
        self.rest = self.rest.rem_euclid(CPU_HZ);
        self.clock = self.clock.clamp(0, 1000);
        self.now = 0;
    }
}
