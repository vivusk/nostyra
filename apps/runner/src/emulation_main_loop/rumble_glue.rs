//! The core's controller motors → the real pads, once per redraw. Nothing shakes while no
//! game time passes: under the pausing menu, during rewind, at the end of the session.
//! After a state, a disc change or a reset the core itself says what holds then.

use std::time::Instant;

use input_mapping::{PadRumble, PORT_COUNT};
use netplay_session::lobby_state::LobbyPhase;

use super::EmulationApp;

const STILL: PadRumble = [0; 2];

/// Where the pads of this computer play.
#[derive(Clone, Copy)]
enum PadPorts {
    /// Local play: the pad in each port is that port's.
    Local,
    /// Online every pad here is the local player's (`None`: a spectator, or no game yet).
    Online(Option<usize>),
}

fn strength_of_pads(ports: PadPorts, core: impl Fn(usize) -> PadRumble) -> [PadRumble; PORT_COUNT] {
    match ports {
        PadPorts::Local => std::array::from_fn(core),
        PadPorts::Online(player) => [player.map_or(STILL, core); PORT_COUNT],
    }
}

impl EmulationApp<'_> {
    /// After this redraw's frames.
    pub(super) fn update_rumble(&mut self) {
        if self.rewind.is_rewinding() {
            return self.stop_rumble();
        }
        let ports = match &self.netplay {
            None => PadPorts::Local,
            Some(np) if *np.runtime.phase() == LobbyPhase::Running => {
                PadPorts::Online(np.runtime.local_player())
            }
            Some(_) => PadPorts::Online(None),
        };
        let pads = strength_of_pads(ports, |port| self.session.rumble(port));
        self.input.gamepads_mut().rumble(pads, Instant::now());
    }

    pub(super) fn stop_rumble(&mut self) {
        let still = [STILL; PORT_COUNT];
        self.input.gamepads_mut().rumble(still, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_the_pads_here_shake_for_the_local_player_only() {
        let core = |port: usize| [port as u16 + 1, 0];
        let local = strength_of_pads(PadPorts::Local, core);
        assert_eq!(local, [[1, 0], [2, 0], [3, 0], [4, 0]]);
        let second = strength_of_pads(PadPorts::Online(Some(1)), core);
        assert_eq!(second, [[2, 0]; PORT_COUNT]);
        let spectator = strength_of_pads(PadPorts::Online(None), core);
        assert_eq!(spectator, [STILL; PORT_COUNT]);
    }
}
