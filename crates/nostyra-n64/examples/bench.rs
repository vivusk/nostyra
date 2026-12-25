//! `cargo run --release -p nostyra-n64 --example bench -- <rom> [warm-up] [frames] [state to
//! start from] [where to leave the last state]`. With `--thread` the RDP draws on a thread of
//! its own, with `--pace` every frame waits for its time as in play, and with `--features
//! profile` it also says how much of the time each unit takes.

use std::sync::LazyLock;
use std::time::Instant;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_n64_libretro::console::Console;
use nostyra_n64_libretro::profile::Unit;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn seconds() -> f64 {
    START.elapsed().as_secs_f64()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let all = args.len();
    args.retain(|arg| arg != "--thread");
    let uses_thread = args.len() < all;
    let all = args.len();
    args.retain(|arg| arg != "--pace");
    let is_paced = args.len() < all;
    let number = |i: usize, default| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let rom = std::fs::read(args.first().ok_or(
        "usage: bench [--thread] [--pace] <rom> [warm-up] [frames] [state] [last state]",
    )?)?;
    let mut console = Console::new(&rom).ok_or("not a game")?;
    console.draw_on_a_thread(uses_thread);
    let (warm_up, frames) = (number(1, 60), number(2, 600));
    if let Some(path) = args.get(3) {
        if !console.load_state(&std::fs::read(path)?) {
            return Err("not a state of this game".into());
        }
    }
    let period = if !is_paced {
        0.0
    } else if console.is_pal() {
        1.0 / 50.0
    } else {
        1.0 / 60.0
    };
    let mut times = Vec::new();
    // Sums since the start, frame by frame.
    let (mut units, mut counts) = (Vec::new(), Vec::new());
    let mut run = |frames: u32| {
        times.clear();
        units.clear();
        counts.clear();
        let mut next = seconds();
        for _ in 0..frames {
            let early = next - seconds();
            if early > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(early));
            }
            let start = seconds();
            next = start.max(next) + period;
            let outputs = Outputs {
                video: true,
                audio: true,
            };
            console.run_frame(&Input::NONE, outputs);
            console.audio().clear();
            times.push(seconds() - start);
            units.push(console.profile.seconds);
            counts.push((
                console.profile.instructions,
                console.profile.rsp_instructions,
            ));
        }
        let old = std::mem::take(&mut console.profile);
        console.profile.clock = Some(seconds);
        old
    };
    run(warm_up);
    let profile = run(frames);
    let per_frame = 1000.0 / f64::from(frames);
    if is_paced {
        let late = times.iter().filter(|time| **time > period).count();
        print!("{late} of {frames} frames too slow, ");
    }
    let busy: f64 = times.iter().sum();
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by(|a, b| f64::total_cmp(&times[*b], &times[*a]));
    times.sort_by(f64::total_cmp);
    let slow = |of_hundred: usize| {
        let place = (times.len() * of_hundred).div_ceil(100).max(1) - 1;
        times.get(place).copied().unwrap_or_default() * 1000.0
    };
    println!(
        "{:.3} ms per frame, {:.0} fps, p99 {:.2} ms, slowest {:.2} ms, {}",
        busy * per_frame,
        f64::from(frames) / busy,
        slow(99),
        slow(100),
        if console.draws_on_a_thread() {
            "two threads"
        } else {
            "one thread"
        }
    );
    if let Some(path) = args.get(4) {
        let mut state = vec![0; console.state_size()];
        console.save_state(&mut state);
        std::fs::write(path, state)?;
    }
    if !cfg!(feature = "profile") {
        return Ok(());
    }
    for unit in [Unit::Cpu, Unit::Rsp, Unit::Rdp, Unit::Video] {
        println!(
            "  {unit:?}: {:.3} ms",
            profile.seconds[unit as usize] * per_frame
        );
    }
    let each = |unit: Unit, count: u64| profile.seconds[unit as usize] * 1e9 / count.max(1) as f64;
    let count = |n: u64| n / u64::from(frames);
    let p = &profile;
    println!(
        "  CPU: {} instructions per frame, {:.2} ns each",
        count(p.instructions),
        each(Unit::Cpu, p.instructions)
    );
    println!(
        "  RSP: {} instructions per frame, {:.2} ns each",
        count(p.rsp_instructions),
        each(Unit::Rsp, p.rsp_instructions)
    );
    println!(
        "  RDP: {} pixels per frame in {} shapes, {:.2} ns per pixel",
        count(p.pixels),
        count(p.shapes),
        each(Unit::Rdp, p.pixels)
    );
    println!("  slowest frames (CPU, RSP, RDP, VI; millions of instructions of CPU and RSP):");
    for frame in order.into_iter().take(6) {
        let before = |n: usize| n.checked_sub(1);
        let time = |unit: usize| units[frame][unit] - before(frame).map_or(0.0, |n| units[n][unit]);
        let [cpu, rsp, rdp, video] = [0, 1, 2, 3].map(|unit| time(unit) * 1000.0);
        let (a, b) = counts[frame];
        let (c, d) = before(frame).map_or((0, 0), |n| counts[n]);
        println!(
            "    {frame}: {cpu:.2} {rsp:.2} {rdp:.2} {video:.2}; {:.2} {:.2}",
            (a - c) as f64 / 1e6,
            (b - d) as f64 / 1e6
        );
    }
    // How much the game asks of the machine itself, whatever the host takes for it.
    let share = |cycles: f64| 100.0 * cycles / (93_750_000.0 / 60.0 * f64::from(frames));
    println!(
        "  busy: CPU {:.0} %, RSP {:.0} %, RDP {:.0} %",
        100.0 - share(p.idle as f64),
        share(p.rsp_instructions as f64 * 1.5),
        share(p.rdp_cycles as f64)
    );
    Ok(())
}
