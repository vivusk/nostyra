//! How long a picture takes, and what takes the time:
//! `cargo run --release -p nostyra-psp --example measure -- <game> [option]...`
//!
//! `threads=1,2,4` threads to compare, with the machine's own one; `frames=120` per pass;
//! `passes=3` in turns, so that all get an equally warm processor; `at=60,300` the frames where
//! to measure; `state=<file>` instead of those; `pace` waits for the next sixtieth of a second
//! after each frame, as when somebody plays; `stick=<right>,<down>` holds the stick there, in
//! percent; `hash` prints a number for each state at the end.

use std::error::Error;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_psp_libretro::console::Console;
use nostyra_psp_libretro::costs::Costs;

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

struct Place {
    name: String,
    state: Vec<u8>,
}

/// One for each number of threads.
#[derive(Default)]
struct Results {
    /// Milliseconds per frame, and what they were spent on.
    passes: Vec<(f64, Costs)>,
    frames: Vec<f64>,
}

fn run(
    console: &mut Console,
    state: &[u8],
    frames: u32,
    input: &Input,
    has_pace: bool,
) -> (Vec<f64>, Costs) {
    assert!(console.load_state(state), "the state fits");
    for _ in 0..WARM_UP {
        console.step(input, ALL);
    }
    let before = console.costs();
    let mut next = Instant::now();
    let times = (0..frames).map(|_| {
        let start = now();
        console.step(input, ALL);
        let time = now() - start;
        if has_pace {
            next += Duration::from_nanos(16_683_333);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        time
    });
    let times = times.collect();
    (times, console.costs().minus(&before))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let game = args.next().ok_or("usage: measure <game> [option]...")?;
    let (mut threads, mut frames, mut passes) = (vec![1, 2, 4], 120, 3);
    let (mut at, mut states, mut has_pace, mut has_hash) = (vec![60], Vec::new(), false, false);
    let mut input = Input::NONE;
    for arg in args {
        let (name, value) = arg.split_once('=').unwrap_or((&arg, ""));
        let numbers = || {
            let numbers = value.split(',').map(str::parse::<i32>);
            numbers.collect::<Result<Vec<_>, _>>()
        };
        match name {
            "threads" => threads = numbers()?,
            "frames" => frames = value.parse()?,
            "passes" => passes = value.parse()?,
            "at" => at = numbers()?,
            "pace" => has_pace = true,
            "hash" => has_hash = true,
            "stick" => {
                for (axis, far) in input.sticks[0].iter_mut().zip(numbers()?) {
                    *axis = (far.clamp(-100, 100) * 0x7FFF / 100) as i16;
                }
            }
            "state" => states.push(Place {
                name: value.rsplit('/').next().unwrap_or(value).to_owned(),
                state: std::fs::read(value)?,
            }),
            _ => return Err(format!("unknown option {name}").into()),
        }
    }
    let mut console = Console::open(Path::new(&game))?;
    if states.is_empty() {
        let mut frame = 0;
        for at in at {
            for _ in frame..at {
                console.step(&input, ALL);
            }
            frame = at;
            let mut state = vec![0; console.state_size()];
            console.save_state(&mut state);
            states.push(Place {
                name: format!("frame {at}"),
                state,
            });
        }
    }
    console.set_clock(now);
    println!("ms per frame; vertices and dots: all threads together; wait: drawing on the");
    println!("machine's own thread, or waiting for others");
    for place in &states {
        let mut results: Vec<Results> = threads.iter().map(|_| Results::default()).collect();
        for pass in 0..passes {
            // Back and forth: what comes second finds a warmer processor.
            for i in 0..threads.len() {
                let i = if pass % 2 == 0 {
                    i
                } else {
                    threads.len() - 1 - i
                };
                console.set_threads(threads[i].max(1) as usize - 1);
                let (times, costs) = run(&mut console, &place.state, frames, &input, has_pace);
                let all = times.iter().sum::<f64>() / f64::from(frames);
                results[i].passes.push((all, costs));
                results[i].frames.extend(times);
            }
        }
        for (count, mut results) in threads.iter().zip(results) {
            results.passes.sort_by(|a, b| a.0.total_cmp(&b.0));
            results.frames.sort_by(f64::total_cmp);
            let p99 = results.frames[results.frames.len() * 99 / 100];
            let best = results.passes[0].0;
            let (all, costs) = &results.passes[results.passes.len() / 2];
            let per = |time: f64| time / f64::from(frames);
            let [lists, show, waited] = [costs.lists, costs.show, costs.waited].map(per);
            let late = results.frames.iter().filter(|&&time| time > 16.683);
            println!(
                "{:<14} {count} thr {all:6.2} ms (best {best:5.2}) p99 {p99:6.2} late {:2}% | \
                 cpu {:5.2} lists {lists:4.2} show {show:4.2} wait {waited:5.2} | \
                 vertices {:4.2} dots {:5.2}",
                place.name,
                100 * late.count() / results.frames.len(),
                all - lists - show - waited,
                per(costs.work.vertex_time),
                per(costs.work.dot_time),
            );
        }
        if has_hash {
            let mut state = vec![0; console.state_size()];
            console.save_state(&mut state);
            let hash = state.iter().fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
            });
            println!("{:<14} ends as {hash:016x}", place.name);
        }
    }
    Ok(())
}
