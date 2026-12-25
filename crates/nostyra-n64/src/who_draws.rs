//! Whether it pays to have a thread draw for the RDP.
//!
//! Nearly always. But a game that reads its pictures right after they are ordered waits for
//! the thread each time, and on a phone the thread may have ended up on a slow processor. What
//! happens in the machine is the same either way, so the clock on the wall may decide.

use std::time::Duration;

/// So many frames are looked at together. Games that make a picture in every second, third or
/// fourth frame are then seen with whole pictures.
const TRIAL: u32 = 12;
/// So much waiting is enough to see that it is too much.
const PATIENCE: Duration = Duration::from_millis(5);
/// Turns that show which way is faster when they are close. The scene changes meanwhile.
const TURNS: u32 = 5;
/// How many frames a decision holds: longer each time, up to a few minutes.
const HOLDS: std::ops::RangeInclusive<u32> = 600..=600 << 4;

#[derive(Clone, Copy)]
enum Phase {
    /// The thread draws. Is it waited for a lot?
    Watching,
    /// It is, so the two ways take turns. So long they took so far.
    Trying {
        thread: Duration,
        here: Duration,
        uses_thread: bool,
        turns: u32,
    },
    /// Decided for so many frames.
    Sure { uses_thread: bool, frames: u32 },
}

/// What a frame took.
#[derive(Clone, Copy, Default)]
pub struct Times {
    /// Here, waiting included.
    pub frame: Duration,
    /// Waiting for the thread.
    pub waited: Duration,
    /// The work of the thread.
    pub drawing: Duration,
}

pub struct Judge {
    phase: Phase,
    frames: u32,
    sum: Times,
    hold: u32,
}

impl Judge {
    pub fn new() -> Self {
        Self {
            phase: Phase::Watching,
            frames: 0,
            sum: Times::default(),
            hold: *HOLDS.start(),
        }
    }

    /// After every frame: whether the thread draws the next one.
    pub fn uses_thread(&mut self, times: Times) -> bool {
        self.frames += 1;
        self.sum.frame += times.frame;
        self.sum.waited += times.waited;
        self.sum.drawing += times.drawing;
        let Times {
            frame,
            waited,
            drawing,
        } = self.sum;
        let is_over = self.frames == TRIAL;
        let next = match self.phase {
            // As long as if the drawing had been done here.
            Phase::Watching if waited > PATIENCE && waited > drawing.mul_f32(0.85) => {
                self.decide(false)
            }
            Phase::Watching if is_over && waited > drawing.mul_f32(0.3) => Phase::Trying {
                thread: frame,
                here: Duration::ZERO,
                uses_thread: false,
                turns: 1,
            },
            Phase::Watching if is_over => {
                self.hold = *HOLDS.start();
                Phase::Watching
            }
            Phase::Trying {
                thread,
                here,
                uses_thread: true,
                turns,
            } if is_over => Phase::Trying {
                thread: thread + frame,
                here,
                uses_thread: false,
                turns: turns + 1,
            },
            Phase::Trying {
                thread,
                here,
                turns,
                ..
            } if is_over => {
                let here = here + frame;
                let gain = here.as_secs_f32() / thread.as_secs_f32();
                // The more turns, the smaller a difference is believed.
                let doubt = 0.5 / turns as f32;
                if turns == TURNS || (gain - 1.0).abs() > doubt {
                    // Without the thread the frames are of more even length, which is worth more
                    // than a small gain.
                    self.decide(gain > 1.1)
                } else {
                    Phase::Trying {
                        thread,
                        here,
                        uses_thread: true,
                        turns,
                    }
                }
            }
            Phase::Sure { frames, .. } if self.frames >= frames => Phase::Watching,
            _ => return self.phase.uses_thread(),
        };
        self.phase = next;
        self.frames = 0;
        self.sum = Times::default();
        next.uses_thread()
    }

    fn decide(&mut self, uses_thread: bool) -> Phase {
        let frames = self.hold;
        self.hold = (frames * 2).min(*HOLDS.end());
        Phase::Sure {
            uses_thread,
            frames,
        }
    }
}

impl Phase {
    fn uses_thread(self) -> bool {
        match self {
            Self::Watching => true,
            Self::Trying { uses_thread, .. } | Self::Sure { uses_thread, .. } => uses_thread,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays frames that take so many tenths of milliseconds: the work of the machine, that of
    /// drawing here, that of drawing on the thread, and how much of it is waited for. Returns
    /// how long it took, and how long it would have without the thread.
    fn play(judge: &mut Judge, frames: u32, costs: [u64; 4]) -> (Duration, Duration) {
        let [machine, here, there, waited] = costs.map(|n| Duration::from_micros(n * 100));
        let mut uses_thread = true;
        let mut all = Duration::ZERO;
        for n in 0..frames {
            // Pictures come in every second frame.
            let share = if n % 2 == 0 { 2 } else { 0 };
            let times = if uses_thread {
                Times {
                    frame: (machine + waited) * share,
                    waited: waited * share,
                    drawing: there * share,
                }
            } else {
                Times {
                    frame: (machine + here) * share,
                    ..Times::default()
                }
            };
            all += times.frame;
            uses_thread = judge.uses_thread(times);
        }
        (all, (machine + here) * frames)
    }

    #[test]
    fn a_thread_never_costs_more_than_it_saves() {
        for (costs, saves) in [
            // Nobody waits.
            ([60, 80, 80, 0], true),
            // Waited for, but still of use.
            ([60, 70, 75, 30], true),
            // All of it is waited for, and it takes longer because pages go back and forth.
            ([50, 40, 60, 60], false),
            // On a processor that is three times as slow.
            ([70, 80, 240, 170], false),
            // As fast as without it.
            ([60, 50, 100, 49], false),
        ] {
            let (took, alone) = play(&mut Judge::new(), 10_000, costs);
            if saves {
                let best = alone - Duration::from_micros((costs[1] - costs[3]) * 100) * 10_000;
                assert!(
                    took < best.mul_f32(1.01),
                    "{costs:?}: {took:?} for {best:?}"
                );
            } else {
                assert!(
                    took < alone.mul_f32(1.01),
                    "{costs:?}: {took:?} for {alone:?}"
                );
            }
        }
    }

    #[test]
    fn a_new_scene_is_judged_anew() {
        let mut judge = Judge::new();
        play(&mut judge, 5000, [50, 40, 60, 60]);
        play(&mut judge, 10_000, [60, 80, 80, 0]);
        let (took, _) = play(&mut judge, 1000, [60, 80, 80, 0]);
        assert!(took < Duration::from_micros(6000) * 1010);
        // And one that does not need the thread is found out quickly.
        let (took, alone) = play(&mut judge, 1000, [50, 40, 60, 60]);
        assert!(took < alone.mul_f32(1.02), "{took:?} for {alone:?}");
    }
}
