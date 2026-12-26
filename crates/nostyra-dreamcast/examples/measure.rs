//! How long a frame takes, and what takes the time:
//! `cargo run --release -p nostyra-dreamcast --example measure -- <game> [option]...`
//!
//! `threads=1,2,4` drawing threads to compare, with the machine's own one; `frames=120` per
//! pass; `passes=3` in turns, so that all get an equally warm processor; `pace` waits for the
//! next sixtieth of a second after each frame, as when somebody plays, `pace=both` measures
//! both ways; `at=100,356` the
//! frames where to measure (the four loads of nostyra-test-dc-load.elf by default);
//! `state=<file>` instead of those; `list` prints the time of every frame, too.

use std::error::Error;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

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
}

fn run(console: &mut Console, state: &[u8], frames: u32, pace: bool, results: &mut Results) {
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
        if pace {
            next += Duration::from_nanos(16_683_333);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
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
    let (mut threads, mut frames, mut passes, mut paces) = (vec![1, 2, 4], 120, 3, vec![false]);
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
            "pace" if value == "both" => paces = vec![false, true],
            "pace" => paces = vec![true],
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
    let runs: Vec<(u32, bool)> = paces
        .iter()
        .flat_map(|&pace| threads.iter().map(move |&count| (count, pace)))
        .collect();
    for place in &states {
        let mut results: Vec<Results> = runs.iter().map(|_| Results::default()).collect();
        for _ in 0..passes {
            for ((count, pace), results) in runs.iter().zip(&mut results) {
                console.set_threads(*count as usize - 1);
                run(&mut console, &place.state, frames, *pace, results);
            }
        }
        for ((count, pace), mut results) in runs.iter().zip(results) {
            if lists {
                let times = results.frames.iter().map(|time| format!("{time:.1}"));
                println!("{}", times.collect::<Vec<_>>().join(" "));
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
                "{:<10} {} {count} thr {all:6.2} ms {:4.0} fps  p99 {p99:6.2}  late {:3}% {:3}% | \
                 cpu {cpu:5.2} effects {effects:4.2} tiles {tiles:4.2} prepare {prepare:4.2} draw {draw:5.2} show {show:4.2}",
                place.name,
                if *pace { "at 60 " } else { "always" },
                1000.0 / all,
                late(16.683),
                late(12.512),
            );
        }
    }
    Ok(())
}
