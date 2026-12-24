//! What takes the memory away from the processor: the display and the refreshing.

use nostyra_core_kit::state_fields;

/// The display reads a line in ten bursts of eight bytes.
const BURSTS: u8 = 10;
const BURST_DISTANCE: i64 = 192;
const BURST: i64 = 28;
/// The sprite engine goes on with what it has in the meantime.
const BURST_FOR_SUZY: i64 = 18;
/// Without the display, which refreshes the memory along with it.
const REFRESH_DISTANCE: i64 = 256;
const REFRESH: i64 = 4;

#[derive(Default)]
pub struct Thief {
    /// The next time that it takes the memory.
    pub next: i64,
    bursts: u8,
}

state_fields!(Thief: next, bursts);

impl Thief {
    /// The display starts to read a line; the next one follows after `period`.
    pub fn show_line(&mut self, clock: i64, period: i64) {
        // Lines too short to be shown leave the processor most of their time as well.
        self.bursts = (period / BURST_DISTANCE).clamp(0, BURSTS.into()) as u8;
        self.next = clock + BURST_DISTANCE;
    }

    /// What the processor or the sprite engine loses until `clock`.
    #[inline]
    pub fn due(&self, clock: i64, processor: bool) -> i64 {
        if clock < self.next {
            0
        } else {
            self.count(clock, processor).0
        }
    }

    /// Takes all of that and returns how much it was.
    #[inline]
    pub fn take(&mut self, clock: i64, processor: bool) -> i64 {
        if clock < self.next {
            return 0;
        }
        if self.bursts > 1 && clock < self.next + BURST_DISTANCE {
            // Nearly always it is just one.
            self.bursts -= 1;
            self.next += BURST_DISTANCE;
            return if processor { BURST } else { BURST_FOR_SUZY };
        }
        let (due, bursts, next) = self.count(clock, processor);
        (self.bursts, self.next) = (bursts, next);
        due
    }

    /// The loss until `clock`, which is not before `next`, and what comes after that.
    fn count(&self, clock: i64, processor: bool) -> (i64, u8, i64) {
        let past = clock - self.next;
        let bursts = (past / BURST_DISTANCE + 1).min(self.bursts.into());
        let mut due = bursts * if processor { BURST } else { BURST_FOR_SUZY };
        let left = self.bursts - bursts as u8;
        let mut next = self.next + bursts * BURST_DISTANCE;
        if left == 0 {
            if bursts > 0 {
                // From here to the next line there is nothing to refresh.
                next += 2 * REFRESH_DISTANCE;
            }
            if next <= clock {
                let times = (clock - next) / REFRESH_DISTANCE + 1;
                next += times * REFRESH_DISTANCE;
                if processor {
                    due += times * REFRESH;
                }
            }
        }
        (due, left, next)
    }

    pub fn repair(&mut self, clock: i64) {
        const FAR: i64 = 1 << 16;
        self.next = self.next.clamp(clock - FAR, clock + FAR);
        self.bursts = self.bursts.min(BURSTS);
    }
}
