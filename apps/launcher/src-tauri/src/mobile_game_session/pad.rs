use super::GameSession;
use libretro_host::RETRO_DEVICE_JOYPAD;

impl GameSession {
    pub(super) fn restore_pad_device(&mut self) {
        let Some(device) = self.analog_device else {
            return;
        };
        // PCSX retains its protocol state in the save. Replug from a known digital
        // device to reset a restored pad's mode before sending the toggle.
        self.core
            .set_controller_port_devices(&[RETRO_DEVICE_JOYPAD]);
        if self.analog {
            self.core.set_controller_port_devices(&[device]);
            self.dual_shock.replug();
        }
    }
}

impl GameSession {
    pub(crate) fn analog_pad(&mut self, enabled: bool) -> bool {
        if self.analog_device.is_none() {
            return false;
        }
        if self.analog != enabled {
            self.analog = enabled;
            self.sticks = [0; 4];
            self.restore_pad_device();
        }
        true
    }
    pub(crate) fn sticks(&mut self, values: [i32; 4]) {
        self.sticks = values.map(|v| v.clamp(-32767, 32767) as i16);
    }
}
