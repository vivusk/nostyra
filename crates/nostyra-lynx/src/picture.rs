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
            let color = |pen: u8| colors[usize::from(pen & 15)];
            let mut row = [color(line.pens[0]); WIDTH];
            // Skies and borders are done with that.
            if line.pens != [(line.pens[0] & 15) * 0x11; WIDTH / 2] {
                for (pixels, pens) in row.as_chunks_mut::<2>().0.iter_mut().zip(line.pens) {
                    *pixels = [color(pens >> 4), color(pens)];
                }
            }
            // What is a line for the game may be a column for the player.
            match self.rotation {
                Rotation::None => self.pixels[y * WIDTH..][..WIDTH].copy_from_slice(&row),
                Rotation::Left => {
                    let lines = self.pixels.as_chunks_mut::<HEIGHT>().0;
                    for (line, color) in lines.iter_mut().zip(row) {
                        line[HEIGHT - 1 - y] = color;
                    }
                }
                Rotation::Right => {
                    let lines = self.pixels.as_chunks_mut::<HEIGHT>().0;
                    for (line, color) in lines.iter_mut().rev().zip(row) {
                        line[y] = color;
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
