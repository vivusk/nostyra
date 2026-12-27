//! Runs a disc or a program: `play <file> [fields] [every n fields a line]`.

use std::path::Path;
use std::time::Instant;

use nostyra_core_kit::SavedState;
use nostyra_gamecube_libretro::card::Card;
use nostyra_gamecube_libretro::drawing::Drawing;
use nostyra_gamecube_libretro::gpu::Gpu;
use nostyra_gamecube_libretro::scene::Work;
use nostyra_gamecube_libretro::sound::RATE;
use nostyra_gamecube_libretro::wii::start;

/// Every draw of a field in one line.
fn list(scene: &nostyra_gamecube_libretro::scene::Scene) {
    for (i, work) in scene.work.iter().enumerate() {
        match work {
            Work::Copy(copy) => println!("{i} {copy:?}"),
            Work::Peek(peek) => println!("{i} {peek:?}"),
            Work::Draw(d) => {
                let k = &d.shader;
                let p = &scene.pixel_blocks[d.pixel_block as usize];
                let v = &scene.vertex_blocks[d.vertex_block as usize];
                let position = |n: usize| {
                    let at = d.vertices_at as usize
                        + n * (nostyra_gamecube_libretro::scene::VERTEX_HEAD
                            + 8 * k.coordinates as usize);
                    let number = |j: usize| {
                        let b = &scene.vertices[at + 4 * j..][..4];
                        f32::from_le_bytes([b[0], b[1], b[2], b[3]])
                    };
                    [number(0), number(1), number(2)]
                };
                println!(
                    "{i} n {} blend {:04X} depth {:02X} cull {} scissor {:?} stages {} colour {:06X?} alpha {:06X?} test {:06X} light {:04X?} channels {} fog {:06X} fogc {:.2?} tex {:?} reg {:?} konst {:?} amb {:?} mat {:?} view {:?} proj {:?} m0 {:?} v0 {:?}",
                    d.indices, d.raster.blend, d.raster.depth, d.raster.cull, d.scissor, k.stages,
                    &k.colour_env[..k.stages as usize], &k.alpha_env[..k.stages as usize],
                    k.alpha_test, k.lighting, k.channels, k.fog, &p[17..19], &d.textures[..2], &p[0..4],
                    &p[4..8], &v[200..202], &v[202..204], &v[206..208], &v[204..206], &v[0..3],
                    position(0),
                );
            }
        }
    }
}

/// Writes a picture that every viewer opens.
fn save(path: &str, size: [u32; 2], pixels: &[u8]) -> std::io::Result<()> {
    let mut data = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
    data.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]]),
    );
    std::fs::write(path, data)
}

/// Writes sound that every player opens.
fn save_sound(path: &str, rate: u32, samples: &[i16]) -> std::io::Result<()> {
    let bytes = samples.len() as u32 * 2;
    let mut data = b"RIFF".to_vec();
    data.extend((bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    data.extend(rate.to_le_bytes());
    data.extend((rate * 4).to_le_bytes());
    data.extend(b"\x04\0\x10\0data");
    data.extend(bytes.to_le_bytes());
    data.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, data)
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("which file?")?;
    let fields: u64 = args.next().and_then(|n| n.parse().ok()).unwrap_or(600);
    let every: u64 = args.next().and_then(|n| n.parse().ok()).unwrap_or(60);
    let mut console = start(Path::new(&file), None, false)?;
    // `CARD=file` is the card in the first slot; a new one is made if there is no file.
    let card = std::env::var("CARD").ok();
    if let Some(path) = &card {
        console.exi.cards[0] = match std::fs::read(path) {
            Ok(data) => Some(Card::new(data).ok_or("no memory card")?),
            Err(_) => Some(Card::formatted(0, false)),
        };
    }
    // `PADS=4` plugs four controllers in.
    let pads = std::env::var("PADS").ok().and_then(|n| n.parse().ok());
    for pad in console.hw.pads.iter_mut().take(pads.unwrap_or(1)) {
        pad.plugged = true;
    }
    // `GPU=2` draws with twice the console's resolution; `SHOTS=folder` keeps a picture
    // per line.
    let mut gpu = match std::env::var("GPU").ok().and_then(|n| n.parse().ok()) {
        Some(scale) => Some(Gpu::new(scale)?),
        None => None,
    };
    if let Some(gpu) = &gpu {
        console.gx.recorder.answers = gpu.answers();
    }
    // `USED=file` remembers the pipelines from run to run.
    let used = std::env::var("USED").ok();
    if let (Some(gpu), Some(path)) = (&mut gpu, &used) {
        gpu.expect(&std::fs::read(path).unwrap_or_default());
    }
    let shots = std::env::var("SHOTS").ok();
    // `FROM=3000` says nothing before that field.
    let from: u64 = std::env::var("FROM")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    // `THREAD=1` draws beside the machine; the times are then those of the whole.
    let mut drawing = None;
    if std::env::var("THREAD").is_ok() {
        if let Some(gpu) = gpu.take() {
            let drawn = Drawing::new(gpu, |gpu| gpu.wait()).map_err(|e| e.to_string())?;
            drawing = Some(drawn);
        }
    }
    let slow: Option<f64> = std::env::var("SLOW").ok().and_then(|n| n.parse().ok());
    // `PRESS=600:1000,700:0100` presses Start in field 600 and A in field 700.
    let presses: Vec<(u64, u16)> = std::env::var("PRESS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|press| {
            let (at, buttons) = press.split_once(':')?;
            Some((at.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?))
        })
        .collect();
    console.rounds.off = std::env::var("ROUNDS").as_deref() == Ok("0");
    console.gx.recorder.on = gpu.is_some() || drawing.is_some();
    let mut sound = Vec::new();
    console.sound.wanted = std::env::var("SOUND").is_ok();
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
    if std::env::var("JIT").as_deref() != Ok("0") {
        console.jit = nostyra_gamecube_libretro::jit::Jit::of(console.hw.model).map(Box::new);
    }
    let point = std::env::var("POINT").ok().and_then(|text| {
        let (x, y) = text.split_once(',')?;
        Some([x.parse().ok()?, y.parse().ok()?])
    });
    // `LOAD=file` goes on from a state that `controls` kept.
    if let Ok(path) = std::env::var("LOAD") {
        let state = std::fs::read(path).map_err(|e| e.to_string())?;
        if !console.load_state(&state) {
            return Err("not a state of this game".into());
        }
        console.gx.take_scene();
        let pictures = state.get(console.state_size() + 4..).unwrap_or_default();
        if let Some(gpu) = &mut gpu {
            gpu.restore(pictures);
        }
    }
    let (mut machine, mut record, mut wait) = (0.0f64, 0.0f64, 0.0f64);
    let mut worst = 0.0f64;
    let (mut counts, mut load) = (console.counts, console.gx.load);
    let mut start = Instant::now();
    for field in 1..=fields {
        // Every press lasts five fields.
        console.hw.pads[0].buttons = presses
            .iter()
            .filter(|(at, _)| (*at..at + 5).contains(&{ field }))
            .fold(0, |held, (_, buttons)| held | buttons);
        // The stick goes with the cross.
        let held = console.hw.pads[0].buttons;
        let way = |less: u16, more: u16| match (held & less != 0, held & more != 0) {
            (true, false) => 0x18,
            (false, true) => 0xE8,
            _ => 0x80,
        };
        console.hw.pads[0].stick = [way(1, 2), way(4, 8)];
        // On a Wii the presses are those of a remote, and `POINT=x,y` is where it points.
        console.hold_remote(0, held, point);
        let field_start = Instant::now();
        console.run_field();
        if console.sound.wanted {
            console.take_sound(&mut sound);
        }
        let ran = field_start.elapsed().as_secs_f64() * 1000.0;
        machine += ran;
        if slow.is_some_and(|limit| ran > limit) {
            println!("{field:5} machine {ran:.1} ms");
        }
        if let Some(drawing) = &drawing {
            drawing.draw(console.gx.take_scene());
            let late = field_start.elapsed().as_secs_f64() * 1000.0 - ran;
            if slow.is_some_and(|limit| late > limit) {
                println!("{field:5} waited {late:.1} ms for the drawing");
            }
        }
        if let Some(gpu) = &mut gpu {
            let mut scene = console.gx.take_scene();
            if std::env::var("LIST").is_ok_and(|n| n.parse() == Ok(field)) {
                list(&scene);
                // `UNTIL=100` draws only so much of it, and shows what is there then.
                if let Some(end) = std::env::var("UNTIL").ok().and_then(|n| n.parse().ok()) {
                    let rest = scene.work.split_off(end);
                    let shows = |work: &Work| matches!(work, Work::Copy(copy) if copy.show);
                    scene.work.extend(rest.into_iter().rfind(shows));
                }
            }
            let start = Instant::now();
            gpu.draw(&scene);
            let drawn = start.elapsed().as_secs_f64() * 1000.0;
            record += drawn;
            // `SLOW=8` tells of every field whose commands took longer.
            if slow.is_some_and(|limit| drawn > limit) {
                println!("{field:5} commands {drawn:.1} ms: {:?}", gpu.cost);
            }
            let start = Instant::now();
            gpu.wait();
            wait += start.elapsed().as_secs_f64() * 1000.0;
            worst = worst.max(ran + drawn);
        }
        if field % every == 0 && field >= from {
            let (c, l) = (console.counts, console.gx.load);
            let per = |a: u64, b: u64| (a - b) as f64 / every as f64;
            println!(
                "{field:5} pc {:08X} {:6.2} M ins, idle {:3.0} %, {:4.1} int, {:6.0} draws {:7.0} vert {:7.0} tri {:4.1} copies, {:.1} ms",
                console.cpu.pc,
                per(c.instructions, counts.instructions) / 1e6,
                per(c.idle_cycles, counts.idle_cycles) / 81_081.0,
                per(c.interrupts, counts.interrupts),
                per(l.draws, load.draws),
                per(l.vertices, load.vertices),
                per(l.triangles, load.triangles),
                per(l.copies + l.texture_copies, load.copies + load.texture_copies),
                start.elapsed().as_secs_f64() * 1000.0 / every as f64,
            );
            if let Some(gpu) = &gpu {
                let n = every as f64;
                println!(
                    "      machine {:.2} ms, commands {:.2} ms, GPU {:.2} ms, worst {worst:.1} ms; {:?}",
                    machine / n,
                    record / n,
                    wait / n,
                    gpu.cost
                );
                let in_memory = console.picture_in_memory().map(|(pixels, size)| {
                    let pixels = pixels.iter().flat_map(|p| (p << 8 | 0xFF).to_be_bytes());
                    (pixels.collect(), size.map(|n| n as u32))
                });
                let shown = in_memory.or_else(|| Some((gpu.read_shown()?, gpu.shown_size)));
                if let (Some(folder), Some((pixels, size))) = (&shots, shown) {
                    let path = format!("{folder}/{field:06}.ppm");
                    save(&path, size, &pixels).map_err(|e| e.to_string())?;
                }
            }
            (machine, record, wait, worst) = (0.0, 0.0, 0.0, 0.0);
            (counts, load) = (c, l);
            start = Instant::now();
        }
    }
    #[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
    if let Some(jit) = &console.jit {
        println!("translated: {:?}", jit.work);
    }
    for note in &console.notes {
        println!("note: {note}");
    }
    for lost in &console.gx.lost {
        println!("not a command: {lost}");
    }
    if let Some(drawing) = drawing.take() {
        gpu = drawing.finish();
    }
    if let (Some(gpu), Some(path)) = (&gpu, &used) {
        std::fs::write(path, gpu.used()).map_err(|e| e.to_string())?;
    }
    // `RAM=file` keeps the memory for a look at it.
    if let Ok(path) = std::env::var("RAM") {
        std::fs::write(path, &console.ram).map_err(|e| e.to_string())?;
        let cpu = &console.cpu;
        println!(
            "pc {:08X} lr {:08X} msr {:08X} gpr {:08X?}",
            cpu.pc, cpu.lr, cpu.msr, cpu.gpr
        );
        let mut frame = cpu.gpr[1];
        for _ in 0..12 {
            let back = console.read32(frame);
            print!(" <- {:08X}", console.read32(back.wrapping_add(4)));
            if back == 0 || back == u32::MAX {
                break;
            }
            frame = back;
        }
        println!();
        println!("{}", console.gx.describe());
        let hw = |at: u32| console.hw.get32(at);
        println!(
            "PI {:08X} mask {:08X} PE {:04X}",
            hw(0x3000),
            hw(0x3004),
            console.hw.get(0x100A)
        );
        println!(
            "CP {:04X?}",
            (0..32).map(|i| console.hw.get(i * 2)).collect::<Vec<_>>()
        );
    }
    if let (Some(path), Some(card)) = (&card, &mut console.exi.cards[0]) {
        if card.take_changed() {
            std::fs::write(path, card.data()).map_err(|e| e.to_string())?;
            println!("the card was written");
        }
    }
    println!("text: {}", console.exi.text);
    println!(
        "sound processor: {} M instructions, does not know {:04X?}",
        console.dsp.core.instructions / 1_000_000,
        console.dsp.unknown()
    );
    // `SOUND=file` keeps the sound.
    if let Ok(path) = std::env::var("SOUND") {
        save_sound(&path, RATE.round() as u32, &sound).map_err(|e| e.to_string())?;
    }
    println!("stages: {:?}", console.gx.load.stages);
    Ok(())
}
