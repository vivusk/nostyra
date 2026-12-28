//! RetroPad input of the phones, kept independent of the platform.

use libretro_host::InputSource;

use crate::mobile_touch_controls::sticks_with_c_buttons;

pub struct PadInput {
    buttons: u32,
    sticks: [i16; 4],
    analog: bool,
    pen: Option<[i16; 2]>,
}

impl PadInput {
    /// `buttons`: a RetroPad, and the C buttons above it. `pen`: where it touches.
    pub fn new(buttons: u32, sticks: [i16; 4], analog: bool, pen: Option<[i16; 2]>) -> Self {
        Self {
            buttons,
            sticks: sticks_with_c_buttons(buttons, sticks),
            analog,
            pen,
        }
    }

    /// Reads a port-1 RetroPad button or axis, or the pen.
    pub fn state(&self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        const JOYPAD: u32 = 1;
        const ANALOG: u32 = 5;
        const POINTER: u32 = 6;
        if port != 0 {
            return 0;
        }
        match device {
            JOYPAD if id < 16 => i16::from(self.buttons & (1 << id) != 0),
            ANALOG if self.analog && index < 2 && id < 2 => self.sticks[(index * 2 + id) as usize],
            POINTER if index == 0 => match (self.pen, id) {
                (Some([x, _]), 0) => x,
                (Some([_, y]), 1) => y,
                (Some(_), 2) => 1,
                _ => 0,
            },
            _ => 0,
        }
    }
}

impl InputSource for PadInput {
    fn poll(&mut self) {}
    fn state(&mut self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        PadInput::state(self, port, device, index, id)
    }
}

const L3: u32 = 1 << 14;
const R3: u32 = 1 << 15;
const ANALOG_MODE_COMBO: u32 = L3 | R3;
const CLICK_FRAMES: u8 = 3;

/// Sequences PCSX ReARMed's reserved mode chord and real stick click overlap.
#[derive(Default)]
struct DualShockInput {
    startup_frames: u8,
    overlap_frame: u8,
}

impl DualShockInput {
    /// A replug resets the controller to digital protocol mode.
    fn replug(&mut self) {
        self.startup_frames = 2;
        self.overlap_frame = 0;
    }

    /// Presents each overlapping click in a contiguous three-frame window.
    fn buttons_for_frame(&mut self, buttons: u32) -> u32 {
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

/// `RETRO_DEVICE_JOYPAD`: the pad with its sticks off.
const DIGITAL_PAD: u32 = 1;

/// The switch for the sticks in port 1, on cores that have one.
pub struct AnalogPad {
    /// Turns the sticks on.
    device: u32,
    /// Only for a core that waits for the chord after that.
    chord: Option<DualShockInput>,
    is_on: bool,
}

impl AnalogPad {
    pub fn of_core(core_id: &str) -> Option<Self> {
        let device = system_catalog::mobile_analog_pad_device(core_id)?;
        let needs_chord = system_catalog::mobile_analog_pad_needs_chord(core_id);
        Some(Self {
            device,
            chord: needs_chord.then(DualShockInput::default),
            is_on: false,
        })
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// The player moves the switch. `plug_in` tells the core which device is in the port.
    pub fn switch(&mut self, on: bool, plug_in: impl FnMut(u32)) {
        self.is_on = on;
        self.replug(plug_in);
    }

    /// A state brought back the pad as it was then. Switched on, the sticks stay on. Switched
    /// off, the mode of the state stays: the game may have chosen it. Not on PCSX ReARMed: its
    /// states also hold which pad is plugged in.
    pub fn state_loaded(&mut self, plug_in: impl FnMut(u32)) {
        if self.is_on || self.chord.is_some() {
            self.replug(plug_in);
        }
    }

    /// Our core hears only of a device that is another one than before, and PCSX ReARMed
    /// starts a restored pad again only then: so the digital one always comes first.
    fn replug(&mut self, mut plug_in: impl FnMut(u32)) {
        plug_in(DIGITAL_PAD);
        if self.is_on {
            plug_in(self.device);
            if let Some(chord) = &mut self.chord {
                chord.replug();
            }
        }
    }

    pub fn buttons_for_frame(&mut self, buttons: u32) -> u32 {
        match &mut self.chord {
            Some(chord) if self.is_on => chord.buttons_for_frame(buttons),
            _ => buttons,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use system_catalog::{NOSTYRA_PSX, PSX, SNES};

    /// The devices that `act` plugs in.
    fn devices(act: impl FnOnce(&mut dyn FnMut(u32))) -> Vec<u32> {
        let mut devices = Vec::new();
        act(&mut |device| devices.push(device));
        devices
    }

    #[test]
    fn mobile_switch_of_our_core_never_presses_the_chord() {
        let mut pad = AnalogPad::of_core(NOSTYRA_PSX.id).unwrap();
        assert!(!pad.is_on());
        let none: [u32; 0] = [];
        assert_eq!(devices(|plug_in| pad.state_loaded(plug_in)), none);
        assert_eq!(devices(|plug_in| pad.switch(true, plug_in)), [1, 517]);
        assert!(pad.is_on());
        for buttons in [0, 0, 0, L3, ANALOG_MODE_COMBO, ANALOG_MODE_COMBO | 1] {
            assert_eq!(pad.buttons_for_frame(buttons), buttons);
        }
        assert_eq!(devices(|plug_in| pad.state_loaded(plug_in)), [1, 517]);
        assert_eq!(pad.buttons_for_frame(0), 0);
        assert_eq!(pad.buttons_for_frame(0), 0);
        assert_eq!(devices(|plug_in| pad.switch(false, plug_in)), [1]);
        assert_eq!(devices(|plug_in| pad.state_loaded(plug_in)), none);
    }

    #[test]
    fn mobile_switch_of_pcsx_rearmed_presses_the_chord_after_every_replug() {
        let mut pad = AnalogPad::of_core(PSX.standard_core_id).unwrap();
        assert_eq!(devices(|plug_in| pad.state_loaded(plug_in)), [1]);
        assert_eq!(pad.buttons_for_frame(ANALOG_MODE_COMBO), ANALOG_MODE_COMBO);
        for start in [true, false] {
            let plugged = devices(|plug_in| match start {
                true => pad.switch(true, plug_in),
                false => pad.state_loaded(plug_in),
            });
            assert_eq!(plugged, [1, 517]);
            let frames: Vec<_> = (0..3).map(|_| pad.buttons_for_frame(0)).collect();
            assert_eq!(frames, [0, ANALOG_MODE_COMBO, 0]);
        }
        assert_eq!(devices(|plug_in| pad.switch(false, plug_in)), [1]);
        assert!(AnalogPad::of_core(SNES.standard_core_id).is_none());
    }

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
    fn joypad_preserves_buttons_and_stick_clicks() {
        let pad = PadInput::new((1 << 0) | (1 << 14) | (1 << 15), [0; 4], false, None);
        assert_eq!(pad.state(0, 1, 0, 0), 1);
        assert_eq!(pad.state(0, 1, 0, 8), 0);
        assert_eq!(pad.state(0, 1, 0, 14), 1);
        assert_eq!(pad.state(0, 1, 0, 15), 1);
        assert_eq!(pad.state(0, 1, 0, 16), 0);
    }

    #[test]
    fn analog_reports_four_axes_only_for_enabled_port_one() {
        let mut pad = PadInput::new(0, [-32767, 32767, -123, 456], false, None);
        assert_eq!(pad.state(0, 5, 0, 0), 0);
        pad.analog = true;
        assert_eq!(pad.state(0, 5, 0, 0), -32767);
        assert_eq!(pad.state(0, 5, 0, 1), 32767);
        assert_eq!(pad.state(0, 5, 1, 0), -123);
        assert_eq!(pad.state(0, 5, 1, 1), 456);
        assert_eq!(pad.state(0, 5, 2, 0), 0);
        assert_eq!(pad.state(0, 5, 0, 2), 0);
        assert_eq!(pad.state(1, 5, 0, 0), 0);
    }

    #[test]
    fn mobile_pen_is_the_first_pointer() {
        let mut pad = PadInput::new(0, [0; 4], false, None);
        assert_eq!([0, 1, 2].map(|id| pad.state(0, 6, 0, id)), [0; 3]);
        pad.pen = Some([-300, 20000]);
        assert_eq!(
            [0, 1, 2, 3].map(|id| pad.state(0, 6, 0, id)),
            [-300, 20000, 1, 0]
        );
        assert_eq!(pad.state(0, 6, 1, 2), 0, "a second finger");
        assert_eq!(pad.state(1, 6, 0, 2), 0);
    }
}
