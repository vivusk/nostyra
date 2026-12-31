//! What a run amounts to, in a few numbers: `fingerprint <file> <fields> [presses]`. Two
//! versions of the core that should play a game alike give the same ones. Presses are those
//! of `play`. `LOAD=file` goes on from a state that `controls` kept. Speed comes last: the machine alone, in milliseconds a field.

use std::path::Path;
use std::time::Instant;

use nostyra_core_kit::SavedState;
use nostyra_gamecube_libretro::card::Card;
use nostyra_gamecube_libretro::gpu::Gpu;
use nostyra_gamecube_libretro::wii::start;

/// FNV-1a over words, which is enough to see a difference.
fn add(hash: &mut u64, bytes: &[u8]) {
    let (words, rest) = bytes.as_chunks::<8>();
    let words = words.iter().map(|word| u64::from_le_bytes(*word));
    for word in words.chain(rest.iter().map(|byte| u64::from(*byte))) {
        *hash = (*hash ^ word).wrapping_mul(0x100_0000_01B3).rotate_left(23);
    }
}

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("which file?")?;
    let fields: u64 = arguments.next().and_then(|n| n.parse().ok()).unwrap_or(600);
    let presses: Vec<(u64, u16)> = arguments
        .next()
        .unwrap_or_default()
        .split(',')
        .filter_map(|press| {
            let (at, buttons) = press.split_once(':')?;
            Some((at.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?))
        })
        .collect();
    let mut console = start(Path::new(&path), None, false)?;
    console.exi.cards[0] = Some(Card::formatted(0, false));
    console.sound.wanted = true;
    console.gx.recorder.on = true;
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
    if std::env::var("JIT").as_deref() != Ok("0") {
        console.jit = nostyra_gamecube_libretro::jit::Jit::of(console.hw.model).map(Box::new);
    }
    let mut gpu = Gpu::new(1)?;
    console.gx.recorder.answers = gpu.answers();
    if let Ok(path) = std::env::var("LOAD") {
        let state = std::fs::read(path).map_err(|e| e.to_string())?;
        if !console.load_state(&state) {
            return Err("not a state of this game".into());
        }
        console.gx.take_scene();
        gpu.restore(state.get(console.state_size() + 4..).unwrap_or_default());
    }
    let (mut sound, mut heard, mut seen, mut states) = (Vec::new(), 0u64, 0u64, 0u64);
    let mut times = Vec::new();
    for field in 1..=fields {
        console.hw.pads[0].buttons = presses
            .iter()
            .filter(|(at, _)| (*at..at + 5).contains(&field))
            .fold(0, |held, (_, buttons)| held | buttons);
        let held = console.hw.pads[0].buttons;
        console.hold_remote(0, held, Some([0.0; 2]));
        let start = Instant::now();
        console.run_field();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        console.take_sound(&mut sound);
        for sample in sound.drain(..) {
            add(&mut heard, &sample.to_le_bytes());
        }
        let scene = console.gx.take_scene();
        gpu.draw(&scene);
        gpu.wait();
        if scene.shows() && field % 10 < 2 {
            add(&mut seen, &gpu.read_shown().unwrap_or_default());
        }
        if field % 300 == 0 || field == fields {
            let mut state = vec![0; console.state_size()];
            if !console.save_state(&mut state) {
                return Err("no state".into());
            }
            add(&mut states, &state);
        }
    }
    let average = times.iter().sum::<f64>() / times.len().max(1) as f64;
    times.sort_by(f64::total_cmp);
    let late = times.get(times.len() * 99 / 100).copied().unwrap_or(0.0);
    println!("state {states:016X} picture {seen:016X} sound {heard:016X}; {average:.3} ms, 99 % within {late:.3} ms");
    Ok(())
}
