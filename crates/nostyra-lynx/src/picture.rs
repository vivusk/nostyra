//! The picture for the host: colors, and turned for games that are played upright.

use crate::video::{Line, Video, HEIGHT, WIDTH};

/// How the player holds the console.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    /// The top of what the game draws is on the right: turned a quarter clockwise.
    Left,
    /// The top of what the game draws is on the left.
    Right,
}

pub struct Screen {
    pub rotation: Rotation,
    pixels: Vec<u32>,
    /// The lines as they were when they were last turned into pixels.
    known: Box<[Line; HEIGHT]>,
}

impl Screen {
    pub fn new(rotation: Rotation) -> Self {
        Self {
            rotation,
            pixels: vec![0; WIDTH * HEIGHT],
            known: Box::new([Line::DARK; HEIGHT]),
        }
    }

    pub fn size(rotation: Rotation) -> (usize, usize) {
        match rotation {
            Rotation::None => (WIDTH, HEIGHT),
            Rotation::Left | Rotation::Right => (HEIGHT, WIDTH),
        }
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Brings the pixels up to date with the last complete frame.
    pub fn update(&mut self, video: &Video) {
        let lines = self.known.iter_mut().zip(video.frame());
        for (y, (known, line)) in lines.enumerate() {
            if known == line {
                continue;
            }
            *known = *line;
            let colors = colors(line);
            let pens = line.pens.iter().flat_map(|pens| [pens >> 4, pens & 15]);
            let colors = pens.map(|pen| colors[usize::from(pen)]);
            match self.rotation {
                Rotation::None => {
                    let target = &mut self.pixels[y * WIDTH..][..WIDTH];
                    for (pixel, color) in target.iter_mut().zip(colors) {
                        *pixel = color;
                    }
                }
                Rotation::Left => {
                    let column = self.pixels[HEIGHT - 1 - y..].iter_mut().step_by(HEIGHT);
                    for (pixel, color) in column.zip(colors) {
                        *pixel = color;
                    }
                }
                Rotation::Right => {
                    // From the bottom up: the last pixel of column `y` comes first.
                    let end = (WIDTH - 1) * HEIGHT + y + 1;
                    let column = self.pixels[..end].iter_mut().rev().step_by(HEIGHT);
                    for (pixel, color) in column.zip(colors) {
                        *pixel = color;
                    }
                }
            }
        }
    }
}

fn colors(line: &Line) -> [u32; 16] {
    if !line.on {
        return [0; 16];
    }
    std::array::from_fn(|pen| {
        let green = u32::from(line.palette[pen] & 15);
        let blue_red = u32::from(line.palette[16 + pen]);
        (blue_red & 15) << 16 | green << 8 | blue_red >> 4
    })
    .map(|color: u32| color * 0x11)
}
