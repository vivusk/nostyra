//! Suzy's sprite engine: walks the list of sprite control blocks (SCBs) and paints.
//!
//! It works while the processor sleeps, and can be interrupted between any two lines on the
//! screen. What it needs to go on is in the registers and in `Engine`.

use nostyra_core_kit::state_fields;

use crate::bus::Ram;
use crate::sprite_paint::{paint, Kind, Target};
use crate::sprite_source::{Row, SourceLine};
use crate::sprite_timing::{self as timing, RowWork};
use crate::suzy::{register, Suzy, NO_COLLISIONS, STRETCH_HEIGHT};

pub const HEIGHT: i32 = 102;
const BYTES_PER_LINE: u16 = 80;

/// Bits of SPRCTL0.
const FLIP_X: u8 = 0x20;
const FLIP_Y: u8 = 0x10;
/// Bits of SPRCTL1.
const LITERAL: u8 = 0x80;
const REUSE_PALETTE: u8 = 0x08;
const SKIP: u8 = 0x04;
const START_UP: u8 = 0x02;
const START_LEFT: u8 = 0x01;
/// Of SPRCOLL.
const SPRITE_NO_COLLISIONS: u8 = 0x20;
/// In the collision depository: no pixel of the sprite was on the screen.
const NEVER_ON_SCREEN: u8 = 0x80;

const QUADRANTS: u8 = 4;

/// What the engine does next.
const NEXT_BLOCK: u8 = 0;
const NEXT_LINE: u8 = 1;
const ROWS: u8 = 2;

pub struct Engine {
    pub busy: bool,
    /// Report in the depository whether the sprite was on the screen.
    pub report_presence: bool,
    phase: u8,
    /// SPRGO was just written.
    starting: bool,
    /// Lines on the screen that the current line of source data still makes.
    rows_left: u8,
    control: [u8; 2],
    collision: u8,
    /// How often the direction has changed.
    turns: u8,
    left: bool,
    up: bool,
    highest_hit: u8,
    seen: bool,
    palette: [u8; 16],
}

state_fields!(Engine: busy, report_presence, phase, starting, rows_left, control, collision, turns, left, up, highest_hit, seen, palette);

impl Default for Engine {
    fn default() -> Self {
        Self {
            busy: false,
            report_presence: false,
            phase: NEXT_BLOCK,
            starting: false,
            rows_left: 0,
            control: [0; 2],
            collision: 0,
            turns: 0,
            left: false,
            up: false,
            highest_hit: 0,
            seen: false,
            palette: std::array::from_fn(|pen| pen as u8),
        }
    }
}

/// Work space, empty whenever the engine is not at work.
pub struct Workbench {
    line: SourceLine,
    line_is_read: bool,
    row: Row,
}

impl Workbench {
    pub fn new() -> Self {
        Self {
            line: SourceLine::new(),
            line_is_read: false,
            row: Row::new(),
        }
    }
}

fn ram_word(ram: &Ram, at: u16) -> u16 {
    u16::from_le_bytes([ram[usize::from(at)], ram[usize::from(at.wrapping_add(1))]])
}

impl Engine {
    pub fn start(&mut self, report_presence: bool) {
        self.busy = true;
        self.report_presence = report_presence;
        self.phase = NEXT_BLOCK;
        self.starting = true;
    }

    fn kind(&self) -> u8 {
        self.control[0] & 7
    }

    fn depth(&self) -> u32 {
        u32::from(self.control[0] >> 6) + 1
    }

    /// Whether the sprite is mirrored left to right and upside down.
    fn flips(&self) -> [bool; 2] {
        [FLIP_X, FLIP_Y].map(|flip| self.control[0] & flip != 0)
    }

    /// Whether the first quadrant goes to the left, and up.
    fn starts(&self) -> [bool; 2] {
        let [flip_x, flip_y] = self.flips();
        [
            (self.control[1] & START_LEFT != 0) != flip_x,
            (self.control[1] & START_UP != 0) != flip_y,
        ]
    }

    /// Damaged save states must not lead out of the tables.
    pub fn repair(&mut self) {
        self.phase = self.phase.min(ROWS);
        if self.phase == ROWS && self.rows_left == 0 {
            self.phase = NEXT_LINE;
        }
        self.turns = self.turns.min(QUADRANTS);
        self.palette = self.palette.map(|pen| pen & 15);
        self.highest_hit &= 15;
    }
}

impl Suzy {
    /// Lets the engine work until it is done or `deadline` is reached; returns the clock.
    pub fn paint_sprites(
        &mut self,
        ram: &mut Ram,
        bench: &mut Workbench,
        mut clock: i64,
        deadline: i64,
    ) -> i64 {
        // Since the last time the program may have changed the data.
        bench.line_is_read = false;
        if std::mem::take(&mut self.engine.starting) {
            clock += timing::START;
        }
        while self.engine.busy && clock < deadline {
            clock += match self.engine.phase {
                NEXT_BLOCK => self.read_block(ram),
                NEXT_LINE => {
                    bench.line_is_read = false;
                    self.next_line(ram)
                }
                _ => self.next_row(ram, bench),
            };
        }
        clock
    }

    fn read_block(&mut self, ram: &Ram) -> i64 {
        let block = self.registers.word(register::NEXT);
        if block >> 8 == 0 || self.stop {
            self.engine.busy = false;
            return timing::LIST_END;
        }
        let byte = |offset: u16| ram[usize::from(block.wrapping_add(offset))];
        self.registers.set_word(register::BLOCK, block);
        self.engine.control = [byte(0), byte(1)];
        self.engine.collision = byte(2);
        self.registers
            .set_word(register::NEXT, ram_word(ram, block.wrapping_add(3)));
        let control = byte(1);
        if control & SKIP != 0 {
            return timing::SKIPPED_BLOCK;
        }

        let mut at = block.wrapping_add(5);
        let mut load = |registers: &mut crate::suzy::Registers, register: usize| {
            registers.set_word(register, ram_word(ram, at));
            at = at.wrapping_add(2);
        };
        let mut time = timing::BLOCK;
        let registers = &mut self.registers;
        for register in [register::DATA, register::X, register::Y] {
            load(registers, register);
        }
        let reload = control >> 4 & 3;
        if reload >= 1 {
            load(registers, register::WIDTH);
            load(registers, register::HEIGHT);
            time += timing::BLOCK_SIZES;
        }
        registers.set_word(register::STRETCH, 0);
        registers.set_word(register::TILT, 0);
        if reload >= 2 {
            load(registers, register::STRETCH);
        }
        if reload == 3 {
            load(registers, register::TILT);
        }
        if control & REUSE_PALETTE == 0 {
            self.read_palette(ram, at);
            time += timing::BLOCK_PALETTE;
        }

        let engine = &mut self.engine;
        engine.highest_hit = 0;
        engine.seen = false;
        engine.turns = 0;
        [engine.left, engine.up] = engine.starts();
        self.registers.set_word(register::TILT_SUM, 0);
        self.start_quadrant();
        time
    }

    fn read_palette(&mut self, ram: &Ram, at: u16) {
        // The hardware loses its way when the palette crosses into a new page like this.
        let bytes = if at & 0xFF == 0xFA { 6 } else { 8 };
        for i in 0..bytes {
            let pens = ram[usize::from(at.wrapping_add(i))];
            self.engine.palette[usize::from(2 * i)] = pens >> 4;
            self.engine.palette[usize::from(2 * i + 1)] = pens & 15;
        }
    }

    fn start_quadrant(&mut self) {
        let engine = &mut self.engine;
        engine.phase = NEXT_LINE;
        let started_up = engine.starts()[1];
        // The first quadrant paints the reference point; one on the other side begins
        // next to it.
        let mut y = self.registers.word(register::Y);
        if engine.up != started_up {
            y = if engine.up {
                y.wrapping_sub(1)
            } else {
                y.wrapping_add(1)
            };
        }
        self.registers.set_word(register::ROW, y);
        // Up starts from zero, down from the offset. That the side before flipping counts here
        // as well is a guess, by what is known for left and right.
        let sum = if engine.up != engine.flips()[1] {
            0
        } else {
            self.registers.word(register::HEIGHT_OFFSET)
        };
        self.registers.set_word(register::HEIGHT_SUM, sum);
    }

    /// Looks at the first byte of a line: how far away the next one is.
    fn next_line(&mut self, ram: &mut Ram) -> i64 {
        let data = self.registers.word(register::DATA);
        match ram[usize::from(data)] {
            0 => self.finish_sprite(ram),
            1 => {
                self.registers
                    .set_word(register::DATA, data.wrapping_add(1));
                let engine = &mut self.engine;
                engine.turns += 1;
                if engine.turns >= QUADRANTS {
                    return self.finish_sprite(ram);
                }
                // Down right, up right, up left, down left, and around; before flipping.
                let [flip_x, flip_y] = engine.flips();
                if (engine.left != flip_x) == (engine.up != flip_y) {
                    engine.up = !engine.up;
                } else {
                    engine.left = !engine.left;
                }
                self.start_quadrant();
                timing::QUADRANT
            }
            length => {
                let sum = u32::from(self.registers.word(register::HEIGHT_SUM))
                    + u32::from(self.registers.word(register::HEIGHT));
                self.registers
                    .set_word(register::HEIGHT_SUM, (sum & 0xFF) as u16);
                self.engine.rows_left = (sum >> 8) as u8;
                if self.engine.rows_left == 0 {
                    self.registers
                        .set_word(register::DATA, data.wrapping_add(length.into()));
                    return timing::EMPTY_LINE;
                }
                self.engine.phase = ROWS;
                0
            }
        }
    }

    fn finish_sprite(&mut self, ram: &mut Ram) -> i64 {
        let engine = &mut self.engine;
        engine.phase = NEXT_BLOCK;
        let reports_hits = Kind::of(engine.kind()).detects
            && engine.collision & SPRITE_NO_COLLISIONS == 0
            && self.control & NO_COLLISIONS == 0;
        if reports_hits || engine.report_presence {
            let mut value = if reports_hits { engine.highest_hit } else { 0 };
            if engine.report_presence && !engine.seen {
                value |= NEVER_ON_SCREEN;
            }
            let at = self
                .registers
                .word(register::BLOCK)
                .wrapping_add(self.registers.word(register::DEPOSITORY));
            ram[usize::from(at)] = value;
            return timing::SPRITE_END + timing::DEPOSITORY;
        }
        timing::SPRITE_END
    }

    fn next_row(&mut self, ram: &mut Ram, bench: &mut Workbench) -> i64 {
        let y = self.registers.word(register::ROW);
        let line = i32::from(y.wrapping_sub(self.registers.word(register::SCREEN_Y)) as i16);
        let mut time = if (0..HEIGHT).contains(&line) {
            self.paint_row(ram, bench, line as u16)
        } else if (line < 0) == self.engine.up {
            timing::ROW_MOVING_AWAY
        } else {
            timing::CLIPPED_ROW
        };

        let step = if self.engine.up { 0xFFFF } else { 1 };
        let registers = &mut self.registers;
        registers.set_word(register::ROW, y.wrapping_add(step));
        let stretch = registers.word(register::STRETCH);
        if stretch != 0 {
            let width = registers.word(register::WIDTH).wrapping_add(stretch);
            registers.set_word(register::WIDTH, width);
            if self.control & STRETCH_HEIGHT != 0 {
                let height = registers.word(register::HEIGHT).wrapping_add(stretch);
                registers.set_word(register::HEIGHT, height);
            }
            time += timing::STRETCHED;
        }
        let tilt = registers.word(register::TILT);
        if tilt != 0 {
            let sum = registers.word(register::TILT_SUM).wrapping_add(tilt);
            registers.set_word(register::TILT_SUM, sum & 0xFF);
            let shift = i16::from((sum >> 8) as i8);
            let x = registers.word(register::X).wrapping_add_signed(shift);
            registers.set_word(register::X, x);
            time += timing::TILTED;
        }

        self.engine.rows_left -= 1;
        if self.engine.rows_left == 0 {
            let data = registers.word(register::DATA);
            let length = ram[usize::from(data)];
            registers.set_word(register::DATA, data.wrapping_add(length.into()));
            self.engine.phase = NEXT_LINE;
        }
        time
    }

    fn paint_row(&mut self, ram: &mut Ram, bench: &mut Workbench, line: u16) -> i64 {
        let registers = &self.registers;
        let engine = &mut self.engine;
        let started_left = engine.starts()[0];
        let mut x = i32::from(
            registers
                .word(register::X)
                .wrapping_sub(registers.word(register::SCREEN_X)) as i16,
        );
        if engine.left != started_left {
            x += if engine.left { -1 } else { 1 };
        }
        let leads_away = if engine.left {
            x < 0
        } else {
            x >= Row::WIDTH as i32
        };
        if leads_away {
            return timing::CLIPPED_ROW;
        }

        if !bench.line_is_read {
            bench.line_is_read = true;
            let data = registers.word(register::DATA);
            bench.line.read(
                ram,
                data.wrapping_add(1),
                usize::from(ram[usize::from(data)]).saturating_sub(1),
                engine.depth(),
                engine.control[1] & LITERAL != 0,
                &engine.palette,
            );
        }
        // Left starts from zero, right from the offset. For a flipped sprite the side before
        // flipping counts: "ALPINE FLIP" of lynx-tests, measured on a real console, needs it.
        let sum = if engine.left != engine.flips()[0] {
            0
        } else {
            registers.word(register::WIDTH_OFFSET)
        };
        bench.row.lay_out(
            bench.line.pens(),
            x,
            engine.left,
            registers.word(register::WIDTH),
            sum,
        );

        let mut work = RowWork {
            pens: bench.row.used,
            all_pens: bench.line.pens().len(),
            packets: bench.line.packets,
            bytes: bench.line.bytes,
            outputs: bench.row.to - bench.row.from,
            ..RowWork::default()
        };
        if work.outputs > 0 {
            engine.seen = true;
            let row_at = line * BYTES_PER_LINE;
            let kind = Kind::of(engine.kind());
            let collides = kind.collides
                && engine.collision & SPRITE_NO_COLLISIONS == 0
                && self.control & NO_COLLISIONS == 0;
            let target = Target {
                video: registers.word(register::VIDEO).wrapping_add(row_at),
                collision: collides
                    .then(|| registers.word(register::COLLISION).wrapping_add(row_at)),
                number: engine.collision & 15,
            };
            let hit = paint(ram, &bench.row, kind, &target, &mut work);
            engine.highest_hit = engine.highest_hit.max(hit);
        }
        work.time()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_count_of_quadrants_comes_to_an_end() {
        let mut suzy = Suzy::default();
        suzy.engine.start(false);
        (suzy.engine.phase, suzy.engine.turns) = (NEXT_LINE, u8::MAX);
        suzy.engine.repair();
        // Nothing but changes of the quadrant, and no other sprite.
        let mut ram: Box<Ram> = Box::new([1; crate::bus::RAM_SIZE]);
        let clock = suzy.paint_sprites(&mut ram, &mut Workbench::new(), 0, 100_000);
        assert!(!suzy.engine.busy && clock < 100_000);
    }
}
