//! How long the parts of a field take in real play: `speed <file> <state> <fields> <script>`,
//! with a state and a script as `controls` has them. Each row goes on from the same state and
//! does more than the one before: the machine alone, sound, the list of draws, drawing.
//! `JIT=0` interprets, `GRIP=name` chooses the Wii's controls, `USED=file` makes the
//! pipelines of an earlier run first, `SLOW=10` tells of every part that took longer.

use std::path::Path;
use std::time::Instant;

use nostyra_core_kit::SavedState;
use nostyra_gamecube_libretro::console::Console;
use nostyra_gamecube_libretro::gpu::Gpu;
use nostyra_gamecube_libretro::wii::{start, Grip};

#[path = "shared/script.rs"]
mod script;

/// Until the code is translated and the pipelines are there.
const BEGINNING: usize = 120;

fn show(name: &str, times: &mut [f64]) {
    times.sort_by(f64::total_cmp);
    let count = times.len().max(1);
    let average = times.iter().sum::<f64>() / count as f64;
    let at = |part: usize| times.get(count * part / 100).copied().unwrap_or(0.0);
    let last = times.last().copied().unwrap_or(0.0);
    println!(
        "{name:16} {average:6.2} ms, half {:6.2}, 99 % {:6.2}, worst {last:6.2}",
        at(50),
        at(99)
    );
}

/// Blocks translated so far.
fn work(console: &Console) -> u64 {
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
    return console.jit.as_ref().map_or(0, |jit| jit.work.blocks);
    #[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", unix))))]
    return 0;
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("which file?")?;
    let state = args.next().ok_or("which state?")?;
    let state = std::fs::read(state).map_err(|e| e.to_string())?;
    let fields: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(600);
    let script = args.next().unwrap_or_default();
    let scale = std::env::var("SCALE").ok().and_then(|n| n.parse().ok());
    let scale: u32 = scale.unwrap_or(1);
    let grip = std::env::var("GRIP").map_or(Grip::default(), |name| Grip::of(&name));
    for (sound, list, draw) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        let mut console = start(Path::new(&file), None, false)?;
        #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
        if std::env::var("JIT").as_deref() != Ok("0") {
            console.jit = nostyra_gamecube_libretro::jit::Jit::of(console.hw.model).map(Box::new);
        }
        let mut gpu = if draw { Some(Gpu::new(scale)?) } else { None };
        if let Some(gpu) = &gpu {
            console.gx.recorder.answers = gpu.answers();
        }
        console.sound.wanted = sound;
        console.gx.recorder.on = list;
        if !console.load_state(&state) {
            return Err("not a state of this game".into());
        }
        if let Some(gpu) = &mut gpu {
            gpu.restore(state.get(console.state_size() + 4..).unwrap_or_default());
        }
        if let (Some(gpu), Ok(path)) = (&mut gpu, std::env::var("USED")) {
            gpu.expect(&std::fs::read(path).map_err(|e| e.to_string())?);
        }
        let slow: Option<f64> = std::env::var("SLOW").ok().and_then(|n| n.parse().ok());
        let is_slow = |time: f64| slow.is_some_and(|limit| time > limit);
        let (mut machine, mut commands, mut chip) = (Vec::new(), Vec::new(), Vec::new());
        let mut heard = Vec::new();
        let since = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
        for field in 1..=fields {
            console.hold_remotes(&script::input(&script, field as u64), grip);
            let translated = work(&console);
            let start = Instant::now();
            console.run_field();
            console.take_sound(&mut heard);
            let ran = since(start);
            machine.push(ran);
            if is_slow(ran) {
                let new = work(&console) - translated;
                println!("{field:5} machine {ran:.1} ms, {new} new blocks");
            }
            heard.clear();
            let scene = console.gx.take_scene();
            if let Some(gpu) = &mut gpu {
                let start = Instant::now();
                gpu.draw(&scene);
                let drawn = since(start);
                commands.push(drawn);
                if is_slow(drawn) {
                    println!("{field:5} commands {drawn:.1} ms: {:?}", gpu.cost);
                }
                let start = Instant::now();
                gpu.wait();
                chip.push(since(start));
            }
        }
        let name = match (sound, list, draw) {
            (_, _, true) => "all, the machine",
            (_, true, _) => "and a draw list",
            (true, ..) => "and sound",
            _ => "machine",
        };
        show(name, &mut machine[BEGINNING.min(fields)..]);
        if draw {
            show("commands", &mut commands[BEGINNING.min(fields)..]);
            show("graphics chip", &mut chip[BEGINNING.min(fields)..]);
        }
    }
    Ok(())
}
