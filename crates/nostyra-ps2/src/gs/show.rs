//! What the television shows.

use super::memory::Pages;
use super::registers::{bits, csr};
use super::scene::{Circuit, Lines, Show, Work};
use super::Gs;
use crate::screen::Timing;

/// The largest picture that is shown.
pub const LARGEST: [u32; 2] = [1920, 1080];

/// Televisions with two fields flicker where neighbouring lines differ much. Programs have
/// both circuits show the same picture, one a line lower, to mix each line with the next.
/// This picture has all lines at once and does not flicker: here they show the same.
fn undo_mixing(circuits: &mut [Circuit; 2]) {
    let [first, second] = circuits;
    let of = |c: &Circuit| {
        (
            c.base, c.width, c.format, c.zoom, c.from[0], c.at[0], c.size[0],
        )
    };
    let line = |c: &Circuit| c.at[1] - c.from[1] as i32;
    if of(first) == of(second) && (line(first) - line(second)).abs() == 1 {
        first.size[1] = first.size[1].max(second.size[1]);
        *second = *first;
    }
}

impl Gs {
    /// Both circuits as the registers have them, or nothing if the picture is off.
    pub fn show(&self, timing: &Timing) -> Option<Show> {
        let private = &self.private;
        let on = [private.pmode & 1 != 0, private.pmode & 2 != 0];
        let mut circuits = [Circuit::default(); 2];
        for i in 0..2 {
            let (buffer, display) = (private.dispfb[i], private.display[i]);
            let (width, height) = (bits(display, 32, 12) + 1, bits(display, 44, 11) + 1);
            if !on[i] || width == 1 || height == 1 {
                continue;
            }
            let zoom = [bits(display, 23, 4) + 1, bits(display, 27, 2) + 1];
            let at = [
                (bits(display, 0, 12) / zoom[0]) as i32,
                (bits(display, 12, 11) / zoom[1]) as i32,
            ];
            let size = [width / zoom[0], height / zoom[1]];
            circuits[i] = Circuit {
                base: bits(buffer, 0, 9) * 32,
                width: bits(buffer, 9, 6),
                format: bits(buffer, 15, 5),
                from: [bits(buffer, 32, 11), bits(buffer, 43, 11)],
                at,
                size,
                zoom,
            };
        }
        let interlaced = private.smode2 & 1 != 0;
        if interlaced {
            undo_mixing(&mut circuits);
        }
        let mut area: Option<[i32; 4]> = None;
        for Circuit { at, size, .. } in circuits.iter().filter(|c| c.size[0] > 0) {
            let own = [at[0], at[1], at[0] + size[0] as i32, at[1] + size[1] as i32];
            area = Some(area.map_or(own, |all| {
                [
                    all[0].min(own[0]),
                    all[1].min(own[1]),
                    all[2].max(own[2]),
                    all[3].max(own[3]),
                ]
            }));
        }
        let [left, top, right, bottom] = area?;
        // As much as a television has, with nothing around a smaller picture.
        let zoom = [0, 1].map(|i| circuits[0].zoom[i].max(circuits[1].zoom[i]).max(1));
        let full = timing.full(interlaced);
        let own = [right - left, bottom - top];
        let size = [0, 1].map(|i| {
            own[i]
                .max((full[i] / zoom[i]) as i32)
                .min(LARGEST[i] as i32)
        });
        for circuit in &mut circuits {
            circuit.at[0] += (size[0] - own[0]) / 2 - left;
            circuit.at[1] += (size[1] - own[1]) / 2 - top;
        }

        let whole = private.smode2 & 2 != 0;
        let lines = match (interlaced && whole, private.csr & csr::FIELD != 0) {
            (false, _) => Lines::All,
            // The field of this picture is over, and the register has the next one.
            (_, true) => Lines::Upper,
            (_, false) => Lines::Lower,
        };
        Some(Show {
            pmode: private.pmode as u32,
            background: private.bgcolor as u32 & 0xFF_FFFF,
            circuits,
            width: size[0] as u32,
            height: size[1] as u32,
            lines,
            shape: timing.shape(),
        })
    }

    /// The end of a field: hands everything over, with the picture to show.
    pub fn end_field(&mut self, timing: &Timing) {
        self.take_answers();
        self.close();
        self.uploaded = Pages::default();
        if let Some(show) = self.show(timing) {
            if self.low.shows(&show) {
                self.scene.work.push(Work::Show(show));
            }
        }
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::NTSC;

    /// 512 by `height`, seen five times as wide, beginning at a line of the screen and of
    /// the memory.
    fn circuit(gs: &mut Gs, i: usize, height: u64, line: u64, from: u64) {
        gs.private.pmode |= 1 << i;
        gs.private.display[i] = 636 | line << 12 | 4 << 23 | 2559 << 32 | (height - 1) << 44;
        gs.private.dispfb[i] = 8 << 9 | from << 43;
    }

    #[test]
    fn a_low_picture_is_in_the_middle_of_the_screen() {
        let mut gs = Gs::default();
        assert_eq!(gs.show(&NTSC), None);
        gs.private.smode2 = 1;
        circuit(&mut gs, 0, 416, 66, 0);
        let show = gs.show(&NTSC).unwrap();
        assert_eq!([show.width, show.height], [512, 448]);
        assert_eq!(show.circuits[0].at, [0, 16]);
        assert_eq!(show.lines, Lines::All);
        // One field of 262 lines.
        gs.private.smode2 = 0;
        circuit(&mut gs, 0, 224, 25, 0);
        assert_eq!(gs.show(&NTSC).unwrap().height, 224);
    }

    #[test]
    fn circuits_that_mix_neighbouring_lines_show_the_same() {
        for (line, from) in [(51, 0), (50, 1)] {
            let mut gs = Gs::default();
            gs.private.smode2 = 1;
            circuit(&mut gs, 0, 448, 50, 0);
            circuit(&mut gs, 1, 448, line, from);
            let show = gs.show(&NTSC).unwrap();
            assert_eq!(show.height, 448);
            assert_eq!(show.circuits[0], show.circuits[1]);
        }
    }

    #[test]
    fn fields_of_half_the_lines_take_turns() {
        let mut gs = Gs::default();
        gs.private.smode2 = 3;
        circuit(&mut gs, 0, 448, 50, 0);
        assert_eq!(gs.show(&NTSC).unwrap().lines, Lines::Lower);
        gs.private.csr |= csr::FIELD;
        assert_eq!(gs.show(&NTSC).unwrap().lines, Lines::Upper);
    }
}
