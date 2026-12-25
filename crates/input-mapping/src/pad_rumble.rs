//! When a pad's motors must be told something. SDL stops them by itself after a while, so
//! that nothing shakes on when the game hangs; a pad that goes on shaking is told again
//! in time, one that does not change is left alone.

use std::time::{Duration, Instant};

use crate::joypad_state_snapshot::PORT_COUNT;

/// Strength of the strong (low-frequency) and the weak (high-frequency) motor.
pub type PadRumble = [u16; 2];

/// How long a pad shakes unless it is told again.
pub(crate) const LASTS: Duration = Duration::from_millis(1000);
const RENEWED_AFTER: Duration = Duration::from_millis(500);
const STILL: PadRumble = [0; 2];

/// What the pad in each port was last told, and when (`None`: it is still).
#[derive(Default)]
pub(crate) struct RumbleTold([Option<(PadRumble, Instant)>; PORT_COUNT]);

impl RumbleTold {
    /// Whether the pad in `port` must be told `wanted` now; remembers that it was.
    pub fn tell(&mut self, port: usize, wanted: PadRumble, now: Instant) -> bool {
        let told = &mut self.0[port];
        let is_news = match *told {
            None => wanted != STILL,
            Some((old, _)) if old != wanted => true,
            Some((_, at)) => now.duration_since(at) >= RENEWED_AFTER,
        };
        if is_news {
            *told = (wanted != STILL).then_some((wanted, now));
        }
        is_news
    }

    /// Another pad is in `port`: it is still.
    pub fn forget(&mut self, port: usize) {
        self.0[port] = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_is_told_changes_and_reminded_while_it_shakes() {
        let mut told = RumbleTold::default();
        let start = Instant::now();
        let mut tell = |wanted, ms| told.tell(0, wanted, start + Duration::from_millis(ms));
        assert!(!tell(STILL, 0), "it is still already");
        assert!(tell([500, 0], 10));
        assert!(!tell([500, 0], 400));
        assert!(tell([500, 0], 520), "before SDL stops it");
        assert!(!tell([500, 0], 600));
        assert!(tell([500, 9], 610));
        assert!(tell(STILL, 620));
        assert!(!tell(STILL, 5000), "a still pad needs no reminder");
    }

    #[test]
    fn pads_are_told_apart_and_a_new_one_is_still() {
        let mut told = RumbleTold::default();
        let now = Instant::now();
        assert!(told.tell(0, [1, 0], now) && told.tell(1, [1, 0], now));
        told.forget(0);
        assert!(!told.tell(0, STILL, now) && told.tell(1, STILL, now));
    }
}
