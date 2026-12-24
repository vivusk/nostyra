//! TIA, the 2600's picture and sound chip.
//!
//! The chip has no frame buffer: programs change its registers while the beam draws. It is
//! brought up to date when the program touches it. Each object keeps one bit for every pixel
//! of the line it covers; a line is put together from those once it is over, or earlier
//! where a colour changes.

pub mod audio;
mod draw;
mod line_bits;
mod motion;
mod object;
mod registers;
mod state;

use audio::Audio;
use draw::Screen;
use line_bits::{LineBits, WIDTH};
use motion::Motion;
use object::{Kind, Object};

pub use draw::{HEIGHT, WIDTH as PICTURE_WIDTH};

/// Colour clocks in a line, and those of them before the picture begins. The processor's
/// clock has a third of the speed.
pub const LINE: i32 = 228;
const BLANK: i32 = 68;
/// A line in which the objects were moved begins this much later.
const LATE: u8 = 8;

const P0: usize = 0;
const M0: usize = 1;
const P1: usize = 2;
const M1: usize = 3;
const BALL: usize = 4;

/// Bits of `control` (CTRLPF).
const REFLECT: u8 = 1;
const SCORE: u8 = 2;
const FIELD_FIRST: u8 = 4;

/// The two-colour register of each player: the old picture shows if `delayed`.
#[derive(Clone, Copy, Default)]
struct Player {
    new: u8,
    old: u8,
    delayed: bool,
    mirrored: bool,
    size: u8,
}

pub struct Tia {
    /// The colour clock at which the current line began, and how many lines are over.
    pub line_start: i32,
    pub line: i32,
    /// Colour clock within the line up to which everything is done.
    at: i32,
    pub objects: [Object; 5],
    motion: Motion,
    field: [u8; 3],
    field_bits: LineBits,
    players: [Player; 2],
    missiles_on: [bool; 2],
    missiles_hidden: [bool; 2],
    ball_new: bool,
    ball_old: bool,
    ball_delayed: bool,
    control: u8,
    /// The right half of this line's playfield is the mirror image of the left one.
    reflected: bool,
    /// COLUP0, COLUP1, COLUPF, COLUBK.
    colors: [u8; 4],
    collisions: u16,
    vblank: u8,
    vsync: bool,
    /// The program began a vertical sync: the frame ends with this line.
    pub frame_over: bool,
    /// The picture is late in this line, by this many pixels.
    edge: u8,
    /// Pixels before this one are in the picture, and their collisions noticed.
    done: u32,
    pub audio: Audio,
    pub screen: Screen,
}

impl Tia {
    pub fn new() -> Self {
        let mut tia = Self {
            line_start: 0,
            line: 0,
            at: 0,
            objects: [
                Kind::Player,
                Kind::Missile,
                Kind::Player,
                Kind::Missile,
                Kind::Ball,
            ]
            .map(Object::new),
            motion: Motion::default(),
            field: [0; 3],
            field_bits: LineBits::NONE,
            players: Default::default(),
            missiles_on: [false; 2],
            missiles_hidden: [false; 2],
            ball_new: false,
            ball_old: false,
            ball_delayed: false,
            control: 0,
            reflected: false,
            colors: [0; 4],
            collisions: 0,
            vblank: 0,
            vsync: false,
            frame_over: false,
            edge: 0,
            done: 0,
            audio: Audio::default(),
            screen: Screen::new(),
        };
        tia.shape_all();
        tia
    }

    /// Runs up to colour clock `time` and returns the pixel of the line the beam is at.
    #[inline(always)]
    fn run_to(&mut self, time: i32) -> u32 {
        while time - self.line_start >= LINE {
            self.finish_line();
        }
        let at = time - self.line_start;
        if at > self.at {
            if at >= BLANK && self.at < BLANK {
                self.begin_picture();
            }
            self.motion_to(at);
            self.at = at;
        }
        (self.at - BLANK).max(self.edge.into()) as u32
    }

    #[inline(always)]
    fn motion_to(&mut self, at: i32) {
        if self.motion.is_busy() {
            let blank_end = BLANK + i32::from(self.edge);
            self.motion.run(self.at, at, blank_end, &mut self.objects);
        }
    }

    #[inline(always)]
    fn begin_picture(&mut self) {
        self.motion_to(BLANK);
        self.at = BLANK;
        if std::mem::take(&mut self.motion.strobed) {
            self.edge = LATE;
            self.screen.begin_late();
            for object in &mut self.objects {
                object.begin_line(LATE);
            }
        }
    }

    /// Ends the line, wherever the beam is.
    fn finish_line(&mut self) {
        if self.at < BLANK {
            self.begin_picture();
        }
        self.motion_to(LINE);
        self.compose(WIDTH as u32);
        self.screen.finish_line(self.line);
        self.audio.run_to(self.line, LINE);
        self.line_start += LINE;
        self.line += 1;
        self.start_line();
    }

    fn start_line(&mut self) {
        self.at = 0;
        self.done = 0;
        self.edge = 0;
        self.motion.strobed = false;
        for object in &mut self.objects {
            object.begin_line(0);
        }
        self.reflected = self.control & REFLECT != 0;
        self.field_bits = self.field_pixels();
    }

    /// The frame is over: the next one begins with the current line. Returns by how many
    /// colour clocks time goes back.
    pub fn finish_frame(&mut self, time: i32) -> i32 {
        self.run_to(time);
        self.screen.finish_frame(self.line);
        self.audio.finish_frame(self.line);
        self.frame_over = false;
        self.line = 0;
        std::mem::take(&mut self.line_start)
    }

    /// Notices collisions and draws, up to pixel `to`.
    fn compose(&mut self, to: u32) {
        let from = self.done;
        if from >= to {
            return;
        }
        self.done = to;
        for object in &mut self.objects {
            object.show_until(to);
        }
        let shown = [P0, M0, P1, M1, BALL].map(|i| self.objects[i].bits);
        let range = LineBits::range(from.max(self.edge.into()), to);
        if self.vblank & 2 == 0 {
            self.collide(&shown, range);
        }
        if self.screen.wants(self.line) {
            self.draw(&shown, range);
        }
    }

    /// Collisions are kept in the order of the registers: two bits each, CXM0P's first.
    #[inline(always)]
    fn collide(&mut self, shown: &[LineBits; 5], range: LineBits) {
        let [p0, m0, p1, m1, ball] = shown.map(|bits| bits.and(range));
        let field = self.field_bits.and(range);
        let mut hits = 0;
        let mut pairs = |one: LineBits, others: [(LineBits, u16); 2]| {
            if !one.is_empty() {
                for (other, bit) in others {
                    hits |= u16::from(one.meets(other)) << bit;
                }
            }
        };
        pairs(m0, [(p1, 15), (p0, 14)]);
        pairs(m1, [(p0, 13), (p1, 12)]);
        pairs(p0, [(field, 11), (ball, 10)]);
        pairs(p1, [(field, 9), (ball, 8)]);
        pairs(m0, [(field, 7), (ball, 6)]);
        pairs(m1, [(field, 5), (ball, 4)]);
        pairs(ball, [(field, 3), (LineBits::NONE, 2)]);
        pairs(p0, [(p1, 1), (LineBits::NONE, 0)]);
        pairs(m0, [(m1, 0), (LineBits::NONE, 0)]);
        self.collisions |= hits;
    }

    /// The upper two bits of collision register `index`, up to date at `time`.
    pub fn collision(&mut self, index: u16, time: i32) -> u8 {
        let x = self.run_to(time);
        if self.at >= BLANK {
            self.compose(x);
        }
        (self.collisions >> (14 - 2 * index) << 6) as u8
    }

    /// The clock at which the processor goes on if it waits for the next line from `time` on.
    /// It need not wait if one begins right then.
    pub fn next_line(&mut self, time: i32) -> i32 {
        self.run_to(time);
        if self.at == 0 {
            time
        } else {
            self.line_start + LINE
        }
    }
}
