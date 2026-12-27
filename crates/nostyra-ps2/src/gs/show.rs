//! What the television shows.

use super::memory::Pages;
use super::registers::bits;
use super::scene::{Circuit, Show, Work};
use super::Gs;

impl Gs {
    /// Both circuits as the registers have them, or nothing if the picture is off.
    pub fn show(&self) -> Option<Show> {
        let private = &self.private;
        let on = [private.pmode & 1 != 0, private.pmode & 2 != 0];
        let mut circuits = [Circuit::default(); 2];
        let mut area: Option<[i32; 4]> = None;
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
        for circuit in &mut circuits {
            circuit.at[0] -= left;
            circuit.at[1] -= top;
        }

        Some(Show {
            pmode: private.pmode as u32,
            background: private.bgcolor as u32 & 0xFF_FFFF,
            circuits,
            width: (right - left).clamp(1, 1024) as u32,
            height: (bottom - top).clamp(1, 1024) as u32,
        })
    }

    /// The end of a field: hands everything over, with the picture to show.
    pub fn end_field(&mut self) {
        self.take_answers();
        self.close();
        self.uploaded = Pages::default();
        if let Some(show) = self.show() {
            self.scene.work.push(Work::Show(show));
        }
        self.flush();
    }
}
