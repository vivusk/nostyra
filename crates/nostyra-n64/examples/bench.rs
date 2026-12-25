//! `cargo run --release -p nostyra-n64 --example bench -- <rom> [warm-up] [frames]`. With
//! `--features profile` it also says how much of the time each unit takes.

use std::sync::LazyLock;
use std::time::Instant;

use nostyra_core_kit::{Input, Outputs};
use nostyra_n64_libretro::console::Console;
use nostyra_n64_libretro::profile::Unit;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn seconds() -> f64 {
    START.elapsed().as_secs_f64()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if !cfg!(feature = "profile") {
        return nostyra_core_kit::bench::run::<Console>();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let rom = std::fs::read(
        args.first()
            .ok_or("usage: bench <rom> [warm-up] [frames]")?,
    )?;
    let mut console = Console::new(&rom).ok_or("not a game")?;
    let (warm_up, frames) = (number(1, 60), number(2, 600));
    let mut run = |frames: u32| {
        for _ in 0..frames {
            let outputs = Outputs {
                video: true,
                audio: true,
            };
            console.run_frame(&Input::NONE, outputs);
            nostyra_core_kit::Machine::audio(&mut console).clear();
        }
        let old = std::mem::take(&mut console.profile);
        console.profile.clock = Some(seconds);
        old
    };
    run(warm_up);
    let start = seconds();
    let profile = run(frames);
    let all = seconds() - start;
    let per_frame = 1000.0 / f64::from(frames);
    println!(
        "{:.3} ms per frame, {:.0} fps",
        all * per_frame,
        f64::from(frames) / all
    );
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
