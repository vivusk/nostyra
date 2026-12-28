use super::GameSession;
use crate::mobile_touch_controls::{grip_option, lid_option, pen_pointer};

impl GameSession {
    /// The player moves the switch for the sticks. `false`: this core has none.
    pub(crate) fn analog_pad(&mut self, enabled: bool) -> bool {
        let Some(pad) = &mut self.analog else {
            return false;
        };
        if pad.is_on() != enabled {
            self.sticks = [0; 4];
            let core = &mut self.core;
            pad.switch(enabled, |device| {
                core.set_controller_port_devices(&[device]);
            });
        }
        true
    }

    pub(crate) fn sticks(&mut self, values: [i32; 4]) {
        self.sticks = values.map(|v| v.clamp(-32767, 32767) as i16);
    }

    /// The pen on a pixel of the touch screen, or off it. `false`: this core has no such screen.
    pub(crate) fn pen(&mut self, at: Option<[i32; 2]>) -> bool {
        let geometry = self.core.av_info().geometry;
        let size = [geometry.base_width, geometry.base_height];
        let pointer = |at| self.spec.and_then(|spec| pen_pointer(spec, at, size));
        self.pen = at.and_then(pointer);
        pointer([0; 2]).is_some()
    }

    /// Folds the console, or unfolds it. `false`: this one has no lid.
    pub(crate) fn lid(&mut self, closed: bool) -> bool {
        let option = self.spec.and_then(|spec| lid_option(spec, closed));
        if let Some((key, value)) = option {
            self.core.set_core_option(key, value);
        }
        option.is_some()
    }

    /// How the player holds a Wii Remote from now on (`grip_option`). `false`: this core knows
    /// no such way.
    pub(crate) fn grip(&mut self, index: usize) -> bool {
        let option = self.spec.and_then(|spec| grip_option(spec, index));
        if let Some((key, value)) = option {
            self.core.set_core_option(key, value);
        }
        option.is_some()
    }
}
