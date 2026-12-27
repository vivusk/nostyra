//! Pictures as PNG files, without packing them.

use std::path::Path;

fn check(data: &[u8]) -> u32 {
    let mut sum = u32::MAX;
    for byte in data {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    !sum
}

pub fn save_png(path: &Path, [width, height]: [u32; 2], rgba: &[u8]) -> std::io::Result<()> {
    let mut lines = Vec::new();
    for line in rgba.chunks_exact(width as usize * 4) {
        lines.push(0);
        lines.extend(
            line.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]]),
        );
    }
    let mut packed = vec![0x78, 0x01];
    let count = lines.len().div_ceil(65535);
    for (i, part) in lines.chunks(65535).enumerate() {
        packed.push(u8::from(i + 1 == count));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &lines {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    packed.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([8, 2, 0, 0, 0]);
    for (name, data) in [
        (b"IHDR", &header),
        (b"IDAT", &packed),
        (b"IEND", &Vec::new()),
    ] {
        out.extend((data.len() as u32).to_be_bytes());
        let part = [&name[..], data].concat();
        out.extend(&part);
        out.extend(check(&part).to_be_bytes());
    }
    std::fs::write(path, out)
}

/// Lists the shapes that cover a pixel.
#[allow(dead_code)]
pub fn tell_at(scene: &nostyra_ps2_libretro::gs::scene::Scene, x: i32, y: i32) {
    use nostyra_ps2_libretro::gs::scene::{Shape, Work};
    let (x, y) = (i64::from(x) * 16 + 8, i64::from(y) * 16 + 8);
    for work in &scene.work {
        let Work::Pass(pass) = work else {
            continue;
        };
        for run in &pass.runs {
            for i in 0..run.count {
                let c = &scene.corners[(run.first + i * 3) as usize..][..3];
                let side = |a: usize, b: usize| {
                    let (a, b) = (&c[a], &c[b]);
                    i64::from(b.x - a.x) * (y - i64::from(a.y))
                        - i64::from(b.y - a.y) * (x - i64::from(a.x))
                };
                let sides = [side(0, 1), side(1, 2), side(2, 0)];
                let covers = match run.shape {
                    Shape::Triangle => {
                        sides.iter().all(|s| *s >= 0) || sides.iter().all(|s| *s <= 0)
                    }
                    _ => {
                        (i64::from(c[0].x)..i64::from(c[1].x)).contains(&x)
                            && (i64::from(c[0].y)..i64::from(c[1].y)).contains(&y)
                    }
                };
                if covers {
                    let look = &scene.looks[run.look as usize];
                    println!("  {i} of {:?} to {:X?}: {look:X?}", run.shape, pass.target);
                    for corner in c {
                        println!("      {corner:?}");
                    }
                }
            }
        }
    }
}

/// Lists what a scene does.
pub fn tell(scene: &nostyra_ps2_libretro::gs::scene::Scene) {
    use nostyra_ps2_libretro::gs::scene::Work;
    println!("scene: {} looks", scene.looks.len());
    for work in &scene.work {
        match work {
            Work::Pass(pass) => {
                println!("  pass {:X?}", pass.target);
                for run in &pass.runs {
                    let l = &scene.looks[run.look as usize];
                    println!(
                        "    {}x {:?} cut {:?} flags {:X} test {:X} alpha {:X} fix {:X} mask {:X} \
                         texture {:X}/{} format {:X} size {:X} clamp {:X?} filter {:X}",
                        run.count,
                        run.shape,
                        run.scissor,
                        l.flags,
                        l.test,
                        l.alpha,
                        l.fix,
                        l.mask,
                        l.texture & 0x3FFF,
                        l.texture >> 14,
                        l.format,
                        l.size,
                        l.clamp,
                        l.filter,
                    );
                    for corner in scene.corners[run.first as usize..].iter().take(3) {
                        println!("      {corner:?}");
                    }
                }
            }
            Work::Upload(upload) => {
                let blocks = &upload.blocks;
                println!(
                    "  upload {} blocks {:X?}.., {} parts",
                    blocks.len(),
                    &blocks[..blocks.len().min(8)],
                    upload.parts.len()
                );
            }
            other => println!("  {other:X?}"),
        }
    }
}

/// A sound file: both sides, 48,000 times a second.
#[allow(dead_code)]
pub fn wave(heard: &[i16]) -> Vec<u8> {
    let bytes = heard.len() as u32 * 2;
    let mut file = Vec::with_capacity(bytes as usize + 44);
    file.extend(b"RIFF");
    file.extend((bytes + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend([1, 0, 2, 0]);
    file.extend(48_000_u32.to_le_bytes());
    file.extend(192_000_u32.to_le_bytes());
    file.extend([4, 0, 16, 0]);
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    file.extend(heard.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

/// Mean and the 99th of 100 for each part of the fields' time, in milliseconds.
#[allow(dead_code)]
pub fn tell_times(measured: &[[f64; 7]]) {
    let names = [
        "whole field without the graphics card",
        "main processor and the rest",
        "vector unit 1 and forming shapes",
        "other computer and sound",
        "preparing the picture",
        "handing it over",
        "then waiting for the graphics card",
    ];
    for (i, name) in names.into_iter().enumerate() {
        let mut times: Vec<f64> = measured.iter().map(|part| part[i] * 1000.0).collect();
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
        let high = times.get(times.len() * 99 / 100).copied().unwrap_or(0.0);
        println!("{name}: mean {mean:.2} ms, p99 {high:.2} ms");
    }
}
