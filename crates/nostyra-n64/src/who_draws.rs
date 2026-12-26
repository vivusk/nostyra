//! Whether it pays to have a thread draw for the RDP.
//!
//! Nearly always. But a game that reads its pictures right after they are ordered waits for
//! the thread each time, and a phone may give the thread a slow processor, or lower the clock
//! because each of two threads is less busy than one. What happens in the machine is the same
//! either way, so the clock on the wall may decide. In doubt the thread rests: without it no
//! frame takes longer than with a single processor.
//!
//! In play there are pauses between frames, and one that takes too long is seen and heard. When
//! frames follow each other without a pause only their sum counts: the drawing of one then
//! reaches into the next, which takes longer although both are done sooner.

use std::time::Duration;

/// So many frames are looked at together. Games that make a picture in every second, third or
/// fourth frame are then seen with whole pictures.
const TRIAL: u32 = 12;
/// The first frames of each way say nothing: the phone has yet to choose its clock again.
const SETTLE: u32 = 6;
/// Nor do the first ones of all, or after so many frames (`TRIAL`) without a picture. A thread that
/// has slept is on a slow processor, or for some pictures on the very one that the machine runs
/// on, until the phone has moved it. And an app is busy when it starts.
const WAKES: u32 = 120;
/// So much waiting in a frame is worth a look.
const PATIENCE: Duration = Duration::from_micros(1500);
/// So many pictures in a row that were only waited for are enough to see that the thread is of no
/// use. A single one may have found it on a processor that the phone soon takes it away from.
const LATE: u32 = 3;
/// If one frame of a trial takes so many times longer than any other, something else has held it
/// up, and one frame would decide. If the way itself has slow frames, there are more of them.
const HELD_UP: f32 = 1.5;
/// So often the trial is made again. Then there is no other way to have it.
const REPEATS: u32 = 2;
/// Turns that show which way is faster when they are close. The scene changes meanwhile.
const TURNS: u32 = 3;
/// So much faster the thread has to be, on average and, in play, in the slowest frames.
const WORTH_IT: f32 = 1.05;
/// How many frames the thread rests: in play longer each time, up to ten seconds. The first
/// decision may have compared two scenes, so it is soon looked at again. A wrong one costs much
/// more than another look at a right one.
const HOLDS: std::ops::RangeInclusive<u32> = 150..=600;
/// So many times longer it stays. That is hardly a risk, but looking again costs some long frames.
const STAYS: u32 = 4;
/// The thread was sent away in a scene with little to do. If frames take so much longer than
/// they did then, that says nothing any more.
const HEAVIER: f32 = 1.5;

#[derive(Clone, Copy)]
enum Phase {
    /// The thread draws. Is it waited for a lot?
    Watching,
    /// It is, so the two ways take turns.
    Trying {
        thread: Way,
        here: Way,
        uses_thread: bool,
        turns: u32,
    },
    /// Decided for so many frames.
    Sure {
        uses_thread: bool,
        frames: u32,
        /// There have been pauses since.
        had_pauses: bool,
        /// What a frame took then, on average.
        usual: Duration,
    },
}

/// What a frame took.
#[derive(Clone, Copy, Default)]
pub struct Times {
    /// Between the frame before and this one.
    pub pause: Duration,
    /// Here, waiting included.
    pub frame: Duration,
    /// Waiting for the thread.
    pub waited: Duration,
    /// The work of the thread.
    pub drawing: Duration,
}

/// How long the frames of some trials took, and the slowest ones of each trial.
#[derive(Clone, Copy, Default)]
struct Way {
    pauses: Duration,
    all: Duration,
    slowest: Duration,
}

impl Way {
    fn and(self, other: Self) -> Self {
        Self {
            pauses: self.pauses + other.pauses,
            all: self.all + other.all,
            slowest: self.slowest + other.slowest,
        }
    }

    /// The host waits for the time of the next frame. What it does itself between two frames
    /// takes less.
    fn has_pauses(self) -> bool {
        self.pauses > self.all / 4
    }

    /// Every frame has plenty of time, as while a game loads. Then it does not matter who
    /// draws, and another scene is about to come.
    fn is_light(self) -> bool {
        self.pauses > self.all * 2
    }

    /// How many times faster this is than `here`, in play by what speaks least for it.
    fn gain_over(self, here: Self) -> f32 {
        let gain = |own: Duration, here: Duration| here.as_secs_f32() / own.as_secs_f32();
        let on_average = gain(self.all, here.all);
        if here.has_pauses() {
            on_average.min(gain(self.slowest, here.slowest))
        } else {
            on_average
        }
    }
}

pub struct Judge {
    phase: Phase,
    /// Frames that do not count yet.
    settling: u32,
    /// The thread has had nothing to do for so many frames.
    idle: u32,
    frames: u32,
    way: Way,
    /// The frame that took longest but for one.
    second: Duration,
    waited: Duration,
    drawing: Duration,
    /// Pictures in a row that took as long as if they had been drawn here.
    late: u32,
    /// Some of the frames that are looked at now were such pictures.
    has_late: bool,
    /// The frames before were already looked at once more because of them.
    looks_again: bool,
    /// So many trials in a row were of no use.
    repeats: u32,
    hold: u32,
}

impl Judge {
    pub fn new() -> Self {
        Self {
            phase: Phase::Watching,
            settling: SETTLE,
            idle: TRIAL,
            frames: 0,
            way: Way::default(),
            second: Duration::ZERO,
            waited: Duration::ZERO,
            drawing: Duration::ZERO,
            late: 0,
            has_late: false,
            looks_again: false,
            repeats: 0,
            hold: *HOLDS.start(),
        }
    }

    /// After every frame: whether the thread draws the next one.
    pub fn uses_thread(&mut self, times: Times) -> bool {
        let uses_thread = self.phase.uses_thread();
        if times.drawing > PATIENCE {
            if self.idle >= TRIAL {
                self.settling = WAKES;
                if matches!(self.phase, Phase::Trying { .. }) {
                    self.phase = Phase::Watching;
                }
                self.look_anew();
            }
            self.idle = 0;
        } else if uses_thread {
            self.idle += 1;
        }
        if self.settling > 0 {
            self.settling -= 1;
            return uses_thread;
        }
        self.frames += 1;
        self.way.pauses += times.pause;
        self.way.all += times.frame;
        if times.frame > self.way.slowest {
            self.second = self.way.slowest;
            self.way.slowest = times.frame;
        } else {
            self.second = self.second.max(times.frame);
        }
        self.waited += times.waited;
        self.drawing += times.drawing;
        // Without a picture there may be some waiting for the screen, which says little.
        if times.drawing > PATIENCE {
            let is_late = times.waited > times.drawing.mul_f32(0.85);
            self.late = if is_late { self.late + 1 } else { 0 };
            self.has_late |= is_late;
        }
        let (way, waited, drawing) = (self.way, self.waited, self.drawing);
        let is_over = self.frames == TRIAL;
        // Of the drawing; where the thread pays, a tenth is usual. And of the frames: without
        // the waiting they would not be much shorter.
        let waits_a_lot = waited > drawing.mul_f32(0.25) && waited > way.all / 10;
        let is_held_up = way.slowest > self.second.mul_f32(HELD_UP) && self.repeats < REPEATS;
        let next = match self.phase {
            _ if way.is_light() && !is_over => return uses_thread,
            _ if way.is_light() => Phase::Watching,
            // It does not matter who draws next to nothing, and pictures may be about to come.
            Phase::Watching if is_over && drawing < way.all / 10 => Phase::Watching,
            Phase::Watching | Phase::Trying { .. } if is_over && is_held_up => {
                self.repeats += 1;
                self.phase
            }
            Phase::Watching if self.late >= LATE => self.decide(false, way, self.frames),
            // Those may have been exceptions, which would speak against the thread in a trial.
            Phase::Watching if is_over && waits_a_lot && self.has_late && !self.looks_again => {
                self.looks_again = true;
                Phase::Watching
            }
            Phase::Watching if is_over && waits_a_lot => Phase::Trying {
                thread: way,
                here: Way::default(),
                uses_thread: false,
                turns: 1,
            },
            Phase::Watching if is_over => {
                self.hold = *HOLDS.start();
                self.looks_again = false;
                Phase::Watching
            }
            Phase::Trying {
                thread,
                here,
                uses_thread: true,
                turns,
            } if is_over => Phase::Trying {
                thread: thread.and(way),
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
                let here = here.and(way);
                let gain = thread.gain_over(here);
                // The more turns, the smaller a gain is believed.
                let is_sure = turns == TURNS || gain > 1.0 + 0.3 / turns as f32;
                if gain < WORTH_IT || is_sure {
                    self.decide(gain >= WORTH_IT, here, turns * TRIAL)
                } else {
                    Phase::Trying {
                        thread,
                        here,
                        uses_thread: true,
                        turns,
                    }
                }
            }
            // Without pauses something else counts than before.
            Phase::Sure {
                uses_thread: false,
                had_pauses: true,
                ..
            } if is_over && way.pauses < way.all / 20 => Phase::Watching,
            // A scene with much more to do.
            Phase::Sure {
                uses_thread: false,
                usual,
                ..
            } if is_over && way.all / TRIAL > usual.mul_f32(HEAVIER) => Phase::Watching,
            Phase::Sure { frames, .. } if is_over && frames <= TRIAL => Phase::Watching,
            Phase::Sure {
                uses_thread,
                frames,
                had_pauses,
                usual,
            } if is_over => Phase::Sure {
                uses_thread,
                frames: frames - TRIAL,
                had_pauses: had_pauses || way.has_pauses(),
                usual,
            },
            _ => return uses_thread,
        };
        if !is_held_up {
            self.repeats = 0;
        }
        self.phase = next;
        self.look_anew();
        if next.uses_thread() != uses_thread {
            self.settling = SETTLE;
            self.late = 0;
            self.looks_again = false;
        }
        next.uses_thread()
    }

    /// Counts from the next frame on.
    fn look_anew(&mut self) {
        self.frames = 0;
        self.way = Way::default();
        self.second = Duration::ZERO;
        self.waited = Duration::ZERO;
        self.drawing = Duration::ZERO;
        self.has_late = false;
    }

    /// `way` is what these last frames took.
    fn decide(&mut self, uses_thread: bool, way: Way, count: u32) -> Phase {
        let mut frames = *HOLDS.start();
        if way.has_pauses() {
            frames = self.hold;
            self.hold = (frames * 2).min(*HOLDS.end());
        }
        Phase::Sure {
            uses_thread,
            frames: if uses_thread { frames * STAYS } else { frames },
            had_pauses: false,
            usual: way.all / count,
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

    const PAUSE: Duration = Duration::from_millis(7);

    /// In the middle of a game.
    fn in_play() -> Judge {
        Judge {
            idle: 0,
            ..Judge::new()
        }
    }

    /// Plays frames that take so many tenths of milliseconds: the work of the machine, that of
    /// drawing here, that of drawing on the thread, and how much of it is waited for. Returns
    /// how long it took, and how long it would have without the thread.
    fn play(judge: &mut Judge, frames: u32, costs: [u64; 4]) -> (Duration, Duration) {
        let mut all = Duration::ZERO;
        play_with(judge, frames, costs, true, &mut all);
        let [machine, here, ..] = costs.map(|n| Duration::from_micros(n * 100));
        (all, (machine + here) * frames)
    }

    /// The same, in the middle of a game. Returns whether the thread draws the next frame.
    fn play_on(judge: &mut Judge, frames: u32, costs: [u64; 4], uses_thread: bool) -> bool {
        let mut all = Duration::ZERO;
        play_with(judge, frames, costs, uses_thread, &mut all)
    }

    fn play_with(
        judge: &mut Judge,
        frames: u32,
        costs: [u64; 4],
        mut uses_thread: bool,
        all: &mut Duration,
    ) -> bool {
        let [machine, here, there, waited] = costs.map(|n| Duration::from_micros(n * 100));
        for n in 0..frames {
            // Pictures come in every second frame.
            let share = if n % 2 == 0 { 2 } else { 0 };
            let times = if uses_thread {
                Times {
                    frame: (machine + waited) * share,
                    waited: waited * share,
                    drawing: there * share,
                    pause: PAUSE,
                }
            } else {
                Times {
                    frame: (machine + here) * share,
                    pause: PAUSE,
                    ..Times::default()
                }
            };
            *all += times.frame;
            uses_thread = judge.uses_thread(times);
        }
        uses_thread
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
            let (took, alone) = play(&mut in_play(), 10_000, costs);
            if saves {
                let best = alone - Duration::from_micros((costs[1] - costs[3]) * 100) * 10_000;
                assert!(
                    took < best.mul_f32(1.01),
                    "{costs:?}: {took:?} for {best:?}"
                );
            } else {
                assert!(
                    took < alone.mul_f32(1.03),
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

    /// Plays frames of these lengths, with the thread and without, in tenths of milliseconds.
    /// Half of the drawing is waited for, and the first frame after a change takes longer.
    /// Returns how many frames had the thread.
    fn play_scene(
        judge: &mut Judge,
        frames: usize,
        pause: Duration,
        [thread, here]: [[u64; 6]; 2],
    ) -> usize {
        let (mut uses_thread, mut has_changed, mut count) = (true, false, 0);
        for n in 0..frames {
            let lengths = if uses_thread { thread } else { here };
            let length = lengths[n % 6] + if has_changed { 150 } else { 0 };
            count += usize::from(uses_thread);
            let time = |n: u64| Duration::from_micros(n * 100);
            let next = judge.uses_thread(Times {
                pause,
                frame: time(length),
                waited: time(if uses_thread { length / 2 } else { 0 }),
                drawing: time(if uses_thread { length } else { 0 }),
            });
            has_changed = next != uses_thread;
            uses_thread = next;
        }
        count
    }

    const HERE: [u64; 6] = [280, 60, 30, 280, 60, 30];
    /// Faster on average, but every other picture takes longer.
    const UNEVEN: [u64; 6] = [310, 60, 30, 150, 70, 30];

    #[test]
    fn the_slowest_frames_count_as_well() {
        let play = |frames, thread| play_scene(&mut in_play(), frames, PAUSE, [thread, HERE]);
        // Found out before the first second is over, and tried again now and then.
        assert_eq!(play(180, UNEVEN), 18);
        assert!(play(20_000, UNEVEN) < 700);
        // Faster in every way.
        let count = play(20_000, [235, 60, 30, 235, 60, 30]);
        assert!(count > 19_400, "{count}");
    }

    /// As when the host runs as fast as it can.
    #[test]
    fn without_pauses_only_the_sum_counts() {
        let ways = [UNEVEN, HERE];
        let mut judge = Judge::new();
        // Some work of the host between the frames is no pause.
        let work = Duration::from_millis(1);
        assert!(play_scene(&mut judge, 20_000, work, ways) > 18_000);
        // In play again, that is found out within seconds.
        assert!(play_scene(&mut judge, 20_000, PAUSE, ways) < 1300);
        // Without pauses the thread is back in a moment.
        assert!(play_scene(&mut judge, 600, Duration::ZERO, ways) > 500);
        // Unless it is no faster at all.
        let slower = [HERE.map(|n| n + 20), HERE];
        assert!(play_scene(&mut Judge::new(), 20_000, Duration::ZERO, slower) < 2000);
    }

    #[test]
    fn a_light_scene_says_nothing_about_the_next() {
        let mut judge = in_play();
        let long = Duration::from_millis(14);
        let mut play = |frames, pause, ways| play_scene(&mut judge, frames, pause, ways);
        let heavy = [[235, 60, 30, 235, 60, 30], HERE];
        // The game begins to load while the two ways take turns.
        assert_eq!(play(30, PAUSE, heavy), 18);
        assert!(play(300, long, [[30; 6], [10; 6]]) > 280);
        assert!(play(600, PAUSE, heavy) > 540);
    }

    /// The scene changes while the two ways take turns, so the wrong one wins.
    #[test]
    fn a_wrong_first_decision_does_not_last() {
        for pause in [PAUSE, Duration::ZERO] {
            let mut judge = in_play();
            let way = Way {
                all: Duration::from_millis(12),
                ..Way::default()
            };
            judge.phase = judge.decide(false, way, 1);
            let even = [235, 60, 30, 235, 60, 30];
            assert!(play_scene(&mut judge, 600, pause, [even, HERE]) > 380);
        }
    }

    /// The thread was on a slow processor for one or two pictures, as at the start of a game.
    #[test]
    fn a_few_slow_pictures_do_not_send_the_thread_away() {
        for slow in [1, 2] {
            let mut judge = in_play();
            let mut frames_here = 0;
            let mut uses_thread = play_on(&mut judge, SETTLE, [60, 80, 80, 5], true);
            uses_thread = play_on(&mut judge, 2 * slow, [60, 80, 200, 180], uses_thread);
            assert!(uses_thread, "{slow}");
            for _ in 0..150 {
                uses_thread = play_on(&mut judge, 2, [60, 80, 80, 5], uses_thread);
                frames_here += u32::from(!uses_thread) * 2;
            }
            // At most one trial.
            assert!(frames_here <= SETTLE + TRIAL, "{slow}: {frames_here}");
        }
    }

    /// The program works hard but draws next to nothing. There is nothing to win.
    #[test]
    fn little_waiting_is_not_looked_into() {
        let mut judge = Judge::new();
        for _ in 0..600 {
            assert!(judge.uses_thread(Times {
                pause: PAUSE,
                frame: Duration::from_millis(12),
                waited: Duration::from_micros(400),
                drawing: Duration::ZERO,
            }));
        }
    }

    /// Frame, waiting and drawing of the first frames of Rogue Squadron in the app on a phone
    /// (Helio G99), in tenths of milliseconds. The new thread is on slow processors at first,
    /// and four times on that of the machine.
    #[rustfmt::skip]
    const APP_STARTS: [[u64; 3]; 30] = [
        [531, 4, 372], [138, 0, 156], [280, 20, 291], [162, 6, 122], [544, 2, 434],
        [370, 11, 119], [722, 63, 494], [598, 21, 82], [580, 15, 585], [129, 11, 160],
        [474, 91, 435], [120, 14, 81], [232, 12, 243], [140, 12, 143], [409, 161, 412],
        [114, 24, 61], [708, 9, 551], [276, 12, 127], [502, 313, 486], [110, 14, 83],
        [185, 12, 184], [95, 11, 97], [695, 512, 702], [102, 13, 70], [184, 12, 186],
        [114, 15, 113], [613, 436, 626], [108, 13, 72], [177, 2, 185], [108, 17, 105],
    ];

    /// Rogue Squadron after that, with the thread and without.
    const APP_RUNS: [[u64; 3]; 2] = [[250, 20, 240], [80, 10, 70]];
    const APP_RUNS_HERE: [u64; 2] = [345, 122];

    fn times([frame, waited, drawing]: [u64; 3]) -> Times {
        let time = |n: u64| Duration::from_micros(n * 100);
        Times {
            pause: time(17),
            frame: time(frame),
            waited: time(waited),
            drawing: time(drawing),
        }
    }

    #[test]
    fn the_start_of_an_app_does_not_send_the_thread_away() {
        let mut judge = Judge::new();
        for (n, frame) in APP_STARTS.into_iter().enumerate() {
            assert!(judge.uses_thread(times(frame)), "{n}");
        }
        for n in 0..3000 {
            assert!(judge.uses_thread(times(APP_RUNS[n % 2])), "{n}");
        }
    }

    /// Something else holds one frame up while the two ways take turns.
    #[test]
    fn a_single_stall_does_not_decide() {
        for pause in [PAUSE, Duration::ZERO] {
            for stall in 0..TRIAL as usize {
                let mut judge = in_play();
                let (mut uses_thread, mut frames_here) = (true, 0);
                for n in 0..300 {
                    let length = if uses_thread {
                        [235, 60, 30]
                    } else {
                        [280, 60, 30]
                    }[n % 3];
                    let is_held_up = n == SETTLE as usize + stall;
                    let length = length + if is_held_up { 600 } else { 0 };
                    frames_here += u32::from(!uses_thread);
                    let waited = if uses_thread { length / 2 } else { 0 };
                    let drawing = if uses_thread { length } else { 0 };
                    uses_thread = judge.uses_thread(Times {
                        pause,
                        ..times([length, waited, drawing])
                    });
                }
                // Its turns, and no rest.
                let turns = TURNS * (SETTLE + TRIAL);
                assert!(frames_here <= turns, "{pause:?} {stall}: {frames_here}");
            }
        }
    }

    /// Super Mario 64 from its start: nothing is drawn for seconds, but the thread does a half of
    /// the screen and is waited for. Then the title comes, with the thread on a slow processor.
    #[test]
    fn neither_an_empty_screen_nor_the_first_pictures_send_the_thread_away() {
        let mut judge = Judge::new();
        for scene in 0..3 {
            for n in 0..400 {
                assert!(judge.uses_thread(times([210, 80, 0])), "{scene} {n}");
            }
            for n in 0..WAKES {
                assert!(judge.uses_thread(times([140, 77, 82])), "{scene} {n}");
            }
            for n in 0..600 {
                assert!(judge.uses_thread(times([110, 10, 90])), "{scene} {n}");
            }
        }
        // It is judged all the same if that goes on.
        let mut frames = 0;
        while judge.uses_thread(times([140, 77, 82])) {
            frames += 1;
        }
        assert!(frames < 4 * TRIAL, "{frames}");
    }

    #[test]
    fn a_heavy_scene_brings_the_thread_back() {
        let mut judge = in_play();
        let way = Way {
            pauses: PAUSE,
            all: Duration::from_millis(6),
            ..Way::default()
        };
        judge.hold = *HOLDS.end();
        judge.phase = judge.decide(false, way, 1);
        // The same scene goes on.
        for _ in 0..200 {
            assert!(!judge.uses_thread(times([60, 0, 0])));
        }
        let mut frames = 0;
        while !judge.uses_thread(times([APP_RUNS_HERE[frames % 2], 0, 0])) {
            frames += 1;
        }
        assert!(frames < 2 * TRIAL as usize, "{frames}");
    }
}
