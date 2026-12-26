//! How long a frame takes, and what takes the time:
//! `cargo run --release -p nostyra-dreamcast --example measure -- <game> [option]...`
//!
//! `threads=1,2,4` drawing threads to compare, with the machine's own one; `frames=120` per
//! pass; `passes=3` in turns, so that all get an equally warm processor; `pace` waits for the
//! next sixtieth of a second after each frame, as when somebody plays, `pace=both` measures
//! at full speed, too; `wait=sleep`, `wait=awake` or `wait=sleep,awake` says how to wait then:
//! asleep, or in a loop that keeps the processor busy, so that the system leaves the thread on
//! a fast one with a high clock; `at=100,356` the frames where to measure (the four loads of
//! nostyra-test-dc-load.elf by default); `state=<file>` instead of those; `clocks` tells which
//! processors the frames ran on, and their clocks; `list` prints the time of every frame.

mod clocks;

use std::error::Error;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use clocks::{Clocks, Sample};
use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_dreamcast_libretro::console::Console;

const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};
/// Frames before the clock counts, for the caches.
const WARM_UP: u32 = 6;

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// What happens between two frames.
#[derive(Clone, Copy, PartialEq)]
enum Wait {
    /// Nothing: as fast as it goes.
    No,
    Asleep,
    Awake,
}

impl Wait {
    fn until(self, next: Instant) {
        match self {
            Self::No => {}
            Self::Asleep => {
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            Self::Awake => {
                while Instant::now() < next {
                    std::hint::spin_loop();
                }
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::No => "always",
            Self::Asleep => "sleep",
            Self::Awake => "awake",
        }
    }
}

/// Milliseconds per frame of one pass: all, then the kinds of work.
struct Pass {
    all: f64,
    units: [f64; 5],
}

struct Place {
    name: String,
    state: Vec<u8>,
}

#[derive(Default)]
struct Results {
    passes: Vec<Pass>,
    frames: Vec<f64>,
    /// One for each frame, or none.
    samples: Vec<Sample>,
}

fn run(
    console: &mut Console,
    state: &[u8],
    frames: u32,
    wait: Wait,
    clocks: Option<&Clocks>,
    results: &mut Results,
) {
    assert!(console.load_state(state), "the state fits");
    for _ in 0..WARM_UP {
        console.step(&Input::NONE, ALL);
    }
    console.bus.profile.time = Default::default();
    let mut all = 0.0;
    let mut next = Instant::now();
    for _ in 0..frames {
        let start = now();
        console.step(&Input::NONE, ALL);
        let time = now() - start;
        all += time;
        results.frames.push(time);
        results.samples.extend(clocks.map(Clocks::sample));
        next += Duration::from_nanos(16_683_333);
        wait.until(next);
    }
    let per_frame = |time: f64| time / f64::from(frames);
    results.passes.push(Pass {
        all: per_frame(all),
        units: console.bus.profile.time.map(per_frame),
    });
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let game = args.next().ok_or("usage: measure <game> [option]...")?;
    let (mut threads, mut frames, mut passes) = (vec![1, 2, 4], 120, 3);
    let (mut waits, mut has_pace, mut has_full_speed) = (vec![Wait::Asleep], false, false);
    let mut clocks = None;
    let mut lists = false;
    let mut at: Vec<u32> = [0, 1, 2, 3].map(|load| load * 256 + 60).into();
    let mut states = Vec::new();
    for arg in args {
        let (name, value) = arg.split_once('=').unwrap_or((&arg, ""));
        let numbers = || {
            value
                .split(',')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
        };
        match name {
            "threads" => threads = numbers()?,
            "frames" => frames = value.parse()?,
            "passes" => passes = value.parse()?,
            "at" => at = numbers()?,
            "pace" => (has_pace, has_full_speed) = (true, value == "both"),
            "wait" => {
                has_pace = true;
                waits = value
                    .split(',')
                    .map(|name| match name {
                        "sleep" => Ok(Wait::Asleep),
                        "awake" => Ok(Wait::Awake),
                        _ => Err(format!("unknown way to wait: {name}")),
                    })
                    .collect::<Result<_, _>>()?;
            }
            "clocks" => clocks = Some(Clocks::open()).filter(|clocks| !clocks.is_empty()),
            "list" => lists = true,
            "state" => states.push(Place {
                name: value.rsplit('/').next().unwrap_or(value).to_owned(),
                state: std::fs::read(value)?,
            }),
            _ => return Err(format!("unknown option {name}").into()),
        }
    }
    let mut console = Console::open(Path::new(&game))?;
    let mut frame = 0;
    if states.is_empty() {
        for at in at {
            while frame < at {
                let video = frame + 2 >= at;
                console.step(
                    &Input::NONE,
                    Outputs {
                        video,
                        audio: false,
                    },
                );
                frame += 1;
            }
            let mut state = vec![0; console.state_size()];
            console.save_state(&mut state);
            states.push(Place {
                name: format!("frame {at}"),
                state,
            });
        }
    }
    console.bus.profile.clock = Some(now);
    println!(
        "ms per frame: cpu = processor and the rest, draw = drawing on this thread or waiting"
    );
    println!("late = frames that took longer than a sixtieth of a second, and than 3/4 of that");
    if !has_pace {
        waits.clear();
    }
    if has_full_speed || !has_pace {
        waits.insert(0, Wait::No);
    }
    let runs: Vec<(u32, Wait)> = waits
        .iter()
        .flat_map(|&wait| threads.iter().map(move |&count| (count, wait)))
        .collect();
    for place in &states {
        let mut results: Vec<Results> = runs.iter().map(|_| Results::default()).collect();
        for pass in 0..passes {
            // Back and forth: what comes second finds a warmer processor.
            for i in 0..runs.len() {
                let i = if pass % 2 == 0 { i } else { runs.len() - 1 - i };
                let (count, wait) = runs[i];
                console.set_threads(count as usize - 1);
                run(
                    &mut console,
                    &place.state,
                    frames,
                    wait,
                    clocks.as_ref(),
                    &mut results[i],
                );
            }
        }
        for ((count, wait), mut results) in runs.iter().zip(results) {
            if lists {
                let times = results.frames.iter().map(|time| format!("{time:.1}"));
                println!("{}", times.collect::<Vec<_>>().join(" "));
            }
            if passes > 1 {
                let each = results.frames.chunks(frames as usize).map(|pass| {
                    let mut pass = pass.to_vec();
                    pass.sort_by(f64::total_cmp);
                    format!("{:.1}", pass[pass.len() * 99 / 100])
                });
                println!("p99 of each pass: {}", each.collect::<Vec<_>>().join(" "));
            }
            if let Some(clocks) = &clocks {
                let mut pairs: Vec<_> = results.frames.iter().zip(&results.samples).collect();
                pairs.sort_by(|a, b| b.0.total_cmp(a.0));
                let slow = pairs.len().div_ceil(20);
                let samples = |count: usize| pairs.iter().take(count).map(|pair| pair.1);
                println!("all frames: {}", clocks.describe(samples(pairs.len())));
                println!("slowest 5%: {}", clocks.describe(samples(slow)));
            }
            results.passes.sort_by(|a, b| a.all.total_cmp(&b.all));
            results.frames.sort_by(f64::total_cmp);
            let Pass { all, units } = &results.passes[results.passes.len() / 2];
            let p99 = results.frames[results.frames.len() * 99 / 100];
            let [tiles, prepare, draw, show, effects] = units;
            let cpu = all - units.iter().sum::<f64>();
            let late = |limit: f64| {
                let count = results.frames.iter().filter(|&&time| time > limit).count();
                100 * count / results.frames.len()
            };
            println!(
                "{:<10} {:<6} {count} thr {all:6.2} ms {:4.0} fps  p99 {p99:6.2}  late {:3}% {:3}% | \
                 cpu {cpu:5.2} effects {effects:4.2} tiles {tiles:4.2} prepare {prepare:4.2} draw {draw:5.2} show {show:4.2}",
                place.name,
                wait.name(),
                1000.0 / all,
                late(16.683),
                late(12.512),
            );
        }
    }
    Ok(())
}
