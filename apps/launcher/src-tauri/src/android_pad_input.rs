//! Android RetroPad input, kept independent of the platform and libretro FFI.

pub struct PadInput {
    pub buttons: u32,
    pub sticks: [i16; 4],
    pub analog: bool,
    pub joypad_map: Option<&'static [u8; 16]>,
}

impl PadInput {
    /// Reads a port-1 RetroPad button or axis, with optional core button remapping.
    pub fn state(&self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        const JOYPAD: u32 = 1;
        const ANALOG: u32 = 5;
        if port != 0 {
            return 0;
        }
        match device {
            JOYPAD if id < 16 => {
                let bit = self
                    .joypad_map
                    .map_or(id, |map| u32::from(map[id as usize]));
                i16::from(self.buttons & (1 << bit) != 0)
            }
            ANALOG if self.analog && index < 2 && id < 2 => self.sticks[(index * 2 + id) as usize],
            _ => 0,
        }
    }
}

const L3: u32 = 1 << 14;
const R3: u32 = 1 << 15;
const ANALOG_MODE_COMBO: u32 = L3 | R3;
const CLICK_FRAMES: u8 = 3;

/// Sequences PCSX ReARMed's reserved mode chord and real stick click overlap.
#[derive(Default)]
pub struct DualShockInput {
    startup_frames: u8,
    overlap_frame: u8,
}

impl DualShockInput {
    /// A replug resets the controller to digital protocol mode.
    pub fn replug(&mut self) {
        self.startup_frames = 2;
        self.overlap_frame = 0;
    }

    /// Presents each overlapping click in a contiguous three-frame window.
    pub fn buttons_for_frame(&mut self, buttons: u32) -> u32 {
        let startup = self.startup_frames;
        self.startup_frames = startup.saturating_sub(1);
        if startup == 1 {
            // The preceding frame cleared the core's edge detector.
            return ANALOG_MODE_COMBO;
        }
        if buttons & 0xffff == ANALOG_MODE_COMBO {
            let click = if self.overlap_frame < CLICK_FRAMES {
                L3
            } else {
                R3
            };
            self.overlap_frame = (self.overlap_frame + 1) % (2 * CLICK_FRAMES);
            return click;
        }
        self.overlap_frame = 0;
        buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_shock_chord_is_reserved_and_overlapping_clicks_stay_contiguous() {
        let mut pad = DualShockInput::default();
        pad.replug();
        assert_eq!(pad.buttons_for_frame(0), 0);
        assert_eq!(pad.buttons_for_frame(0), ANALOG_MODE_COMBO);
        let overlap: Vec<_> = (0..6)
            .map(|_| pad.buttons_for_frame(ANALOG_MODE_COMBO))
            .collect();
        assert_eq!(overlap, [L3, L3, L3, R3, R3, R3]);
        assert_eq!(pad.buttons_for_frame(R3), R3);
        assert_eq!(pad.buttons_for_frame(L3), L3);
        assert_eq!(
            pad.buttons_for_frame(ANALOG_MODE_COMBO | 1),
            ANALOG_MODE_COMBO | 1
        );
    }

    #[test]
    fn joypad_preserves_remapping_and_stick_clicks() {
        let mut pad = PadInput {
            buttons: (1 << 0) | (1 << 14) | (1 << 15),
            sticks: [0; 4],
            analog: false,
            joypad_map: None,
        };
        assert_eq!(pad.state(0, 1, 0, 0), 1);
        assert_eq!(pad.state(0, 1, 0, 8), 0);
        assert_eq!(pad.state(0, 1, 0, 14), 1);
        assert_eq!(pad.state(0, 1, 0, 15), 1);
        assert_eq!(pad.state(0, 1, 0, 16), 0);
        pad.joypad_map = Some(&[1, 10, 2, 3, 4, 5, 6, 7, 0, 9, 11, 8, 12, 13, 14, 15]);
        assert_eq!(pad.state(0, 1, 0, 0), 0);
        assert_eq!(pad.state(0, 1, 0, 8), 1);
    }

    #[test]
    fn analog_reports_four_axes_only_for_enabled_port_one() {
        let mut pad = PadInput {
            buttons: 0,
            sticks: [-32767, 32767, -123, 456],
            analog: false,
            joypad_map: None,
        };
        assert_eq!(pad.state(0, 5, 0, 0), 0);
        pad.analog = true;
        assert_eq!(pad.state(0, 5, 0, 0), -32767);
        assert_eq!(pad.state(0, 5, 0, 1), 32767);
        assert_eq!(pad.state(0, 5, 1, 0), -123);
        assert_eq!(pad.state(0, 5, 1, 1), 456);
        assert_eq!(pad.state(0, 5, 2, 0), 0);
        assert_eq!(pad.state(0, 5, 0, 2), 0);
        assert_eq!(pad.state(1, 5, 0, 0), 0);
        assert_eq!(pad.state(0, 6, 0, 0), 0);
    }
}
