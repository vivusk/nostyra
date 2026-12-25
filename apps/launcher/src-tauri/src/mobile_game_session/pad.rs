use super::GameSession;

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
}
