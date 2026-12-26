//! The Video Interface: timing of the picture, and the filters between RAM and screen.

use std::ops::Range;

use crate::ai::{NTSC_CLOCK, PAL_CLOCK};
use crate::console::{interrupt, Console, Event, CPU_CLOCK, NEVER};
use crate::memory::{Ram, RAM};

pub const MAX_WIDTH: usize = 640;
pub const MAX_HEIGHT: usize = 576;

mod register {
    pub const CONTROL: usize = 0;
    pub const ORIGIN: usize = 1;
    pub const WIDTH: usize = 2;
    pub const INTERRUPT_LINE: usize = 3;
    pub const LINE: usize = 4;
    pub const TOTAL: usize = 6;
    pub const LINE_LENGTH: usize = 7;
    pub const HORIZONTAL: usize = 9;
    pub const VERTICAL: usize = 10;
    pub const X_SCALE: usize = 12;
    pub const Y_SCALE: usize = 13;
}
use register::*;

/// The part of the picture on a television that games fill, or leave black around a smaller
/// one. Dots from the start of a line, and half-lines from the start of a field.
struct Window {
    left: i32,
    top: i32,
    /// Lines at the top that are left out.
    unused: i32,
    dots: i32,
    lines: i32,
}

const NTSC_WINDOW: Window = Window {
    left: 108,
    top: 34,
    unused: 1,
    dots: 640,
    lines: 237,
};
/// Games made for 60 Hz do not fill the additional lines.
const PAL_WINDOW: Window = Window {
    left: 128,
    top: 44,
    unused: 0,
    dots: 640,
    lines: 288,
};

/// Whatever the registers say.
const SHORTEST_FIELD: u64 = CPU_CLOCK / 100;
pub const LONGEST_FIELD: u64 = CPU_CLOCK / 40;

/// Pixels to the left and right of a line that the filters look at.
const MARGIN: usize = 8;
const LINE_BUFFER: usize = MAX_WIDTH + 2 * MARGIN;

/// One line of the picture in RAM. Colours are 0 to 255.
#[derive(Clone)]
pub struct Line {
    colours: [[i16; LINE_BUFFER]; 3],
    /// How much of the pixel is covered, less one: 7 is all of it.
    coverage: [i16; LINE_BUFFER],
}

impl Line {
    pub const BLACK: Self = Self {
        colours: [[0; LINE_BUFFER]; 3],
        coverage: [7; LINE_BUFFER],
    };
}

pub struct Vi {
    pub registers: [u32; 16],
    pub field_start: u64,
    /// Cycles of one field.
    field_length: u64,
    pub odd_field: bool,
    pub pixels: Vec<u32>,
    pub width: usize,
    pub height: usize,
    lines: Box<[Line; 3]>,
    /// Where the last pictures were, by field. The same one twice if they do not lie between
    /// each other.
    places: [Option<Place>; 2],
}

impl Vi {
    pub fn new() -> Self {
        let mut registers = [0; 16];
        registers[INTERRUPT_LINE] = 0x3FF;
        registers[TOTAL] = 525;
        registers[LINE_LENGTH] = 3093;
        Self {
            registers,
            field_start: 0,
            field_length: CPU_CLOCK / 60,
            odd_field: false,
            pixels: vec![0; MAX_WIDTH * MAX_HEIGHT],
            width: 320,
            height: 240,
            lines: Box::new([Line::BLACK, Line::BLACK, Line::BLACK]),
            places: [None; 2],
        }
    }

    fn half_lines(&self) -> u64 {
        u64::from(self.registers[TOTAL] & 0x3FF) + 1
    }

    fn is_interlaced(&self) -> bool {
        self.registers[TOTAL] & 1 == 0
    }

    /// The picture that the registers describe. `None` if nothing is shown.
    pub fn screen(&self, is_pal: bool) -> Option<Screen> {
        let r = &self.registers;
        let kind = r[CONTROL] & 3;
        let stride = (r[WIDTH] & 0xFFF) as usize;
        let bounds = |range: u32| ((range >> 16 & 0x3FF) as i32, (range & 0x3FF) as i32);
        let ((left, right), (top, bottom)) = (bounds(r[HORIZONTAL]), bounds(r[VERTICAL]));
        // From dots and lines of the television to pixels.
        let scaled = |n: i32, scale: u32| (n * (scale & 0xFFF) as i32 + 1023) >> 10;
        let across = |dots: i32| scaled(dots, r[X_SCALE]);
        let down = |lines: i32| scaled(lines, r[Y_SCALE]);

        let window = if is_pal { &PAL_WINDOW } else { &NTSC_WINDOW };
        // The VI leaves the first and the last pixels of a line black while its filters load.
        // Games leave garbage there.
        let (hidden_left, hidden_right) = (across(8), across(7));
        let hidden = hidden_left + hidden_right;
        let canvas = (
            across(window.dots).min(MAX_WIDTH as i32) - hidden,
            down(window.lines),
        );

        // Both fields together show every line of an interlaced picture. If they lie between
        // each other in RAM, each field steps over the lines of the other one. If not, the
        // scale lets each field run over the whole picture.
        let width = across(right - left);
        let is_odd = self.is_interlaced() && self.odd_field;
        let woven = self.is_interlaced()
            && r[CONTROL] & 1 << 6 != 0
            && stride as i32 >= 2 * width.min(MAX_WIDTH as i32);
        let most = (MAX_HEIGHT / if woven { 2 } else { 1 }) as i32;
        let canvas = (canvas.0, canvas.1.min(most));
        // Odd fields come half a line later, and games begin them one line earlier.
        let top = top + if is_odd { 2 } else { 0 };
        let bottom = bottom + if is_odd { 2 } else { 0 };
        let x = across(left - window.left);
        let y = down((top - window.top) / 2 - window.unused);
        // What lies outside is cut off.
        let (cut_left, cut_top) = ((-x).max(0), (-y).max(0));
        let (x, y) = (x + cut_left, y + cut_top);
        let width = (width - cut_left).min(MAX_WIDTH as i32);
        let shown = (width - hidden).min(canvas.0 - x);
        let height = (down((bottom - top) / 2) - cut_top).min(canvas.1 - y);
        if shown <= 0 || height <= 0 || kind < 2 || stride == 0 {
            return None;
        }
        let size = if kind == 3 { 4 } else { 2 };
        let mode = r[CONTROL] >> 8 & 3;
        Some(Screen {
            origin: (r[ORIGIN] as usize & 0x00FF_FFFF)
                + (cut_top as usize * stride + cut_left as usize) * size,
            stride,
            size,
            width: width as usize,
            left: hidden_left as usize,
            place: Place {
                x: x as usize,
                y: y as usize,
                shown: shown as usize,
                height: height as usize,
                canvas: (canvas.0 as usize, canvas.1 as usize),
                woven,
            },
            filters: Filters {
                smooth: mode < 2,
                undither: r[CONTROL] >> 16 & 1 != 0 && kind == 2,
                divot: r[CONTROL] >> 4 & 1 != 0,
                gamma: r[CONTROL] >> 3 & 1 != 0,
            },
        })
    }

    /// Gets ready for a new picture and says what will be on it. `None` if it is black, and
    /// done.
    pub fn begin(&mut self, is_pal: bool) -> Option<Screen> {
        let screen = self.screen(is_pal);
        let place = screen.as_ref().map(|screen| screen.place);
        let field = usize::from(self.odd_field);
        if place.is_none() || place != self.places[field] {
            // Everything around the picture is black.
            if place.is_some_and(|new| new.is_woven_with(self.places[1 - field])) {
                let lines = self.pixels.chunks_exact_mut(MAX_WIDTH);
                lines
                    .skip(1 - field)
                    .step_by(2)
                    .for_each(|line| line.fill(0));
                self.places[field] = place;
            } else {
                self.pixels.fill(0);
                self.places = [place; 2];
            }
        }
        if let Some(place) = place {
            self.width = place.canvas.0;
            self.height = place.canvas.1 * if place.woven { 2 } else { 1 };
        }
        screen
    }

    /// Where some lines of the picture go to, and how many pixels further the next one is.
    fn find(&self, place: &Place, row: usize) -> (usize, usize) {
        let row = place.y + row;
        if place.woven {
            let lower = usize::from(!self.odd_field);
            ((row * 2 + lower) * MAX_WIDTH + place.x, 2 * MAX_WIDTH)
        } else {
            (row * MAX_WIDTH + place.x, MAX_WIDTH)
        }
    }

    pub fn draw(&mut self, screen: &Screen, rows: Range<usize>, ram: &Ram) {
        let (at, step) = self.find(&screen.place, rows.start);
        screen.draw(rows, ram, &mut self.lines, &mut self.pixels[at..], step);
    }

    /// Puts lines in that somebody else has drawn.
    pub fn put(&mut self, screen: &Screen, first: usize, pixels: &[u32]) {
        let (at, step) = self.find(&screen.place, first);
        let targets = self.pixels[at..].chunks_mut(step);
        for (target, line) in targets.zip(pixels.chunks_exact(screen.place.shown)) {
            target[..screen.place.shown].copy_from_slice(line);
        }
    }
}

/// A picture in RAM, and what of it is shown.
#[derive(Clone, Copy)]
pub struct Screen {
    origin: usize,
    /// Pixels from line to line.
    stride: usize,
    /// Bytes per pixel.
    size: usize,
    width: usize,
    /// Pixels on the left that are left out.
    left: usize,
    pub place: Place,
    filters: Filters,
}

/// Where a picture is on the canvas that the frontend gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Place {
    x: usize,
    y: usize,
    pub shown: usize,
    pub height: usize,
    /// Width, and height in lines of one field.
    canvas: (usize, usize),
    /// The two fields lie between each other.
    woven: bool,
}

impl Place {
    /// Whether the other field stays on the screen. It need not begin at the same height.
    fn is_woven_with(&self, other: Option<Self>) -> bool {
        other.is_some_and(|other| self.woven && other.woven && self.canvas == other.canvas)
    }
}

impl Screen {
    fn row(&self, y: usize) -> usize {
        self.origin + y * self.stride * self.size
    }

    /// The part of RAM that some lines are made from. Their neighbours have a part in it.
    pub fn bytes(&self, rows: Range<usize>) -> Range<usize> {
        let (first, last) = (
            rows.start.saturating_sub(1),
            rows.end.min(self.place.height - 1),
        );
        let end = self.row(last) + self.width * self.size;
        self.row(first).min(RAM)..end.min(RAM)
    }

    fn read(&self, ram: &Ram, y: usize, line: &mut Line) {
        if y < self.place.height {
            read_line(ram, self.row(y), self.size, self.width, line);
        } else {
            *line = Line::BLACK;
        }
    }

    /// Draws some lines, each one `step` pixels behind the one before.
    pub fn draw(
        &self,
        rows: Range<usize>,
        ram: &Ram,
        lines: &mut [Line; 3],
        pixels: &mut [u32],
        step: usize,
    ) {
        // There is nothing above the first line.
        self.read(ram, rows.start.wrapping_sub(1), &mut lines[0]);
        self.read(ram, rows.start, &mut lines[1]);
        for (y, output) in rows.zip(pixels.chunks_mut(step)) {
            self.read(ram, y + 1, &mut lines[2]);
            self.filters.show(
                lines,
                self.width,
                self.left,
                &mut output[..self.place.shown],
            );
            lines.rotate_left(1);
        }
    }
}

#[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
fn read_line(ram: &Ram, at: usize, size: usize, width: usize, line: &mut Line) {
    let Line { colours, coverage } = line;
    let [red, green, blue] = colours;
    if at + width * size + 8 > RAM {
        *line = Line::BLACK;
        return;
    }
    if size == 4 {
        for x in 0..width {
            let pixel = ram.read32((at + x * 4) as u32);
            red[MARGIN + x] = (pixel >> 24) as i16;
            green[MARGIN + x] = (pixel >> 16 & 0xFF) as i16;
            blue[MARGIN + x] = (pixel >> 8 & 0xFF) as i16;
            coverage[MARGIN + x] = (pixel >> 5 & 7) as i16;
        }
        return;
    }
    let mut raw = [0u16; MAX_WIDTH];
    let raw = &mut raw[..width];
    for (x, pixel) in raw.iter_mut().enumerate() {
        *pixel = ram.read16((at + x * 2) as u32);
    }
    let hidden = &ram.hidden[at / 2..at / 2 + width];
    let to = MARGIN..MARGIN + width;
    let targets = red[to.clone()]
        .iter_mut()
        .zip(&mut green[to.clone()])
        .zip(&mut blue[to.clone()])
        .zip(&mut coverage[to]);
    for (((((r, g), b), c), pixel), hidden) in targets.zip(raw.iter()).zip(hidden) {
        *r = (pixel >> 8 & 0xF8) as i16;
        *g = (pixel >> 3 & 0xF8) as i16;
        *b = (pixel << 2 & 0xF8) as i16;
        *c = ((pixel & 1) << 2 | u16::from(hidden & 3)) as i16;
    }
}

#[derive(Clone, Copy)]
struct Filters {
    /// Mixes pixels on edges with what is behind them.
    smooth: bool,
    /// Takes the dither pattern of 16-bit pictures away.
    undither: bool,
    /// Takes away single wrong pixels that the first filter leaves.
    divot: bool,
    /// Makes dark colours brighter. (The noise that a game can have on top is left out.)
    gamma: bool,
}

/// Square roots, with 0 and 254 at the ends.
pub const GAMMA: [u8; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        table[n] = 2 * ((n as u32) << 6).isqrt() as u8;
        n += 1;
    }
    table
};

impl Filters {
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    fn show(&self, lines: &[Line; 3], width: usize, left: usize, output: &mut [u32]) {
        let [above, here, below] = lines;
        let mut colours = here.colours;
        let mut any_edge = 0;
        for c in &here.coverage[MARGIN..MARGIN + width] {
            any_edge |= c ^ 7;
        }
        if self.undither {
            for ((out, above), (here, below)) in colours
                .iter_mut()
                .zip(&above.colours)
                .zip(here.colours.iter().zip(&below.colours))
            {
                undither(out, above, here, below, width);
            }
            if any_edge != 0 {
                for x in MARGIN..MARGIN + width {
                    if here.coverage[x] != 7 {
                        for (out, here) in colours.iter_mut().zip(&here.colours) {
                            out[x] = here[x];
                        }
                    }
                }
            }
        }
        if self.smooth && any_edge != 0 {
            for x in MARGIN..MARGIN + width {
                if here.coverage[x] != 7 {
                    let smoothed = smooth(lines, x);
                    for (out, value) in colours.iter_mut().zip(smoothed) {
                        out[x] = value;
                    }
                }
            }
        }
        if self.divot && any_edge != 0 {
            let before = colours;
            for x in MARGIN..MARGIN + width {
                let c = &here.coverage;
                if c[x - 1] & c[x] & c[x + 1] != 7 {
                    for (out, before) in colours.iter_mut().zip(&before) {
                        let (a, b, c) = (before[x - 1], before[x], before[x + 1]);
                        out[x] = a.max(b).min(a.min(b).max(c));
                    }
                }
            }
        }
        if self.gamma {
            for value in colours.as_flattened_mut() {
                *value = GAMMA[*value as usize & 0xFF].into();
            }
        }
        let range = MARGIN + left..MARGIN + left + output.len();
        let [red, green, blue] = &colours;
        let source = red[range.clone()]
            .iter()
            .zip(&green[range.clone()])
            .zip(&blue[range]);
        for (pixel, ((r, g), b)) in output.iter_mut().zip(source) {
            *pixel = (*r as u32 & 0xFF) << 16 | (*g as u32 & 0xFF) << 8 | *b as u32 & 0xFF;
        }
    }
}

/// Each of the eight neighbours that is brighter or darker by itself moves the colour by one
/// step of the eight that the picture in RAM leaves out.
#[inline(always)]
fn undither(
    out: &mut [i16; LINE_BUFFER],
    above: &[i16; LINE_BUFFER],
    here: &[i16; LINE_BUFFER],
    below: &[i16; LINE_BUFFER],
    width: usize,
) {
    let mut sums = [0i16; LINE_BUFFER];
    let middle = &here[MARGIN..MARGIN + width];
    for line in [above, here, below] {
        for shift in 0..3 {
            let from = MARGIN - 1 + shift;
            let neighbours = &line[from..from + width];
            let sums = &mut sums[MARGIN..MARGIN + width];
            for ((sum, neighbour), middle) in sums.iter_mut().zip(neighbours).zip(middle) {
                *sum += i16::from(neighbour > middle) - i16::from(neighbour < middle);
            }
        }
    }
    let out = &mut out[MARGIN..MARGIN + width];
    let sums = &sums[MARGIN..MARGIN + width];
    for ((out, middle), sum) in out.iter_mut().zip(middle).zip(sums) {
        *out = (middle + sum).clamp(0, 255);
    }
}

/// Guesses what is behind a pixel on an edge from the fully covered ones around it: the
/// second brightest and the second darkest of them.
#[inline(always)]
fn smooth(lines: &[Line; 3], x: usize) -> [i16; 3] {
    let [above, here, below] = lines;
    let around = [
        (above, x - 1),
        (above, x + 1),
        (here, x - 2),
        (here, x + 2),
        (below, x - 1),
        (below, x + 1),
    ];
    let open = 7 - here.coverage[x];
    std::array::from_fn(|channel| {
        let own = here.colours[channel][x];
        let mut high = [own; 2];
        let mut low = [own; 2];
        for (line, x) in around {
            if line.coverage[x] == 7 {
                let value = line.colours[channel][x];
                if value > high[0] {
                    high = [value, high[0]];
                } else if value > high[1] {
                    high[1] = value;
                }
                if value < low[0] {
                    low = [value, low[0]];
                } else if value < low[1] {
                    low[1] = value;
                }
            }
        }
        (own + (((high[1] + low[1] - 2 * own) * open + 4) >> 3)).clamp(0, 255)
    })
}

impl Vi {
    /// See `Console::mend_times`.
    pub fn mend(&mut self, now: u64) {
        self.field_length = self.field_length.clamp(SHORTEST_FIELD, LONGEST_FIELD);
        let earliest = now.saturating_sub(2 * LONGEST_FIELD);
        self.field_start = self.field_start.clamp(earliest, now);
    }
}

nostyra_core_kit::state_fields!(Vi: registers, field_start, field_length, odd_field);

impl Console {
    pub(crate) fn start_field(&mut self) {
        let clock = if self.cartridge.is_pal {
            PAL_CLOCK
        } else {
            NTSC_CLOCK
        };
        let line = u64::from(self.vi.registers[LINE_LENGTH] & 0xFFF) + 1;
        let length = self.vi.half_lines() * line * CPU_CLOCK / (clock * 2);
        // Nonsense in the registers must not stop the picture.
        self.vi.field_length = length.clamp(SHORTEST_FIELD, LONGEST_FIELD);
        self.vi.field_start = self.clock;
        self.vi.odd_field = self.vi.is_interlaced() && !self.vi.odd_field;
        self.schedule(Event::Field, self.clock + self.vi.field_length);
        self.schedule_line();
    }

    fn line_time(&self, half_line: u64) -> u64 {
        self.vi.field_start + self.vi.field_length * half_line / self.vi.half_lines()
    }

    fn schedule_line(&mut self) {
        let line = u64::from(self.vi.registers[INTERRUPT_LINE] & 0x3FE);
        let time = self.line_time(line);
        let is_on = self.vi.registers[CONTROL] & 3 != 0;
        let time = if is_on && line < self.vi.half_lines() && time >= self.clock {
            time
        } else {
            NEVER
        };
        self.times[Event::ViLine as usize] = NEVER;
        self.schedule(Event::ViLine, time);
    }

    pub(crate) fn read_vi(&mut self, register: u32, now: u64) -> u32 {
        if register as usize == LINE {
            let gone = now.saturating_sub(self.vi.field_start);
            let line = gone * self.vi.half_lines() / self.vi.field_length;
            return line.min(self.vi.half_lines() - 1) as u32 & !1 | u32::from(self.vi.odd_field);
        }
        self.vi.registers[register as usize & 15]
    }

    pub(crate) fn write_vi(&mut self, register: u32, value: u32, _now: u64) {
        let register = register as usize & 15;
        if register == LINE {
            self.mi_interrupts &= !interrupt::VI;
            self.next_event = 0;
            return;
        }
        self.vi.registers[register] = value;
        if matches!(register, INTERRUPT_LINE | CONTROL) {
            self.schedule_line();
        }
    }
}
