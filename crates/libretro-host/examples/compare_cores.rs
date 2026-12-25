//! Plays a game in two cores and compares picture, sound, battery RAM and speed:
//!
//! `cargo run --release -p libretro-host --example compare_cores -- <core> <core> <rom>
//! [frames] [--pictures <directory>] [--option <key>=<value>]...`
//!
//! Meant for a core of our own next to the one it replaces. Cores start games a few frames
//! apart, so pictures are matched with a shift. `--pictures` writes eight frames of each core
//! as PPM files to look at. `--option` answers core options, for example
//! `mgba_sgb_borders=OFF` for pictures of the same size. Speeds are only right while nothing else keeps the computer busy.

use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Instant;

use libretro_host::{
    AudioSink, CoreSession, InputSource, PixelFormat, SessionConfig, VideoFrame, VideoSink,
};

const MAX_SHIFT: isize = 120;
/// How far apart the same picture may appear once the shift is known.
const NEAR: usize = 30;
const PASSES: usize = 3;
const PICTURES: usize = 8;

type Failure = Box<dyn Error>;

/// Fingerprints of one frame; `None` if it has a single colour and so says nothing.
#[derive(Clone, Copy, Default, PartialEq)]
struct Print {
    /// With the upper five bits of each colour channel.
    colors: Option<u64>,
    /// With colours numbered as they appear: equal if only the palettes differ.
    shapes: Option<u64>,
}

#[derive(Default)]
struct Recorder {
    recording: bool,
    frame: usize,
    print: Print,
    prints: Vec<Print>,
    size: (u32, u32),
    /// Loudness and number of samples of each frame.
    loudness: Vec<f64>,
    samples: usize,
    energy: f64,
    energy_samples: usize,
    pictures: Option<(PathBuf, usize)>,
}

fn rgb(format: PixelFormat, pixel: &[u8]) -> [u8; 3] {
    match format {
        PixelFormat::Xrgb8888 => [pixel[2], pixel[1], pixel[0]],
        PixelFormat::Rgba8888 => [pixel[0], pixel[1], pixel[2]],
        PixelFormat::Rgb565 | PixelFormat::Rgb1555 => {
            let value = u16::from_le_bytes([pixel[0], pixel[1]]);
            let green = if format == PixelFormat::Rgb565 { 6 } else { 5 };
            [
                (value >> (5 + green) << 3) as u8,
                (value >> 5 << (8 - green)) as u8,
                (value << 3) as u8,
            ]
        }
    }
}

fn mix(hash: u64, value: u64) -> u64 {
    (hash ^ value).wrapping_mul(0x100_0000_01B3)
}

impl VideoSink for Recorder {
    fn frame(&mut self, frame: &VideoFrame<'_>) {
        self.size = (frame.width, frame.height);
        if !self.recording {
            return;
        }
        let mut numbers = HashMap::new();
        let (mut colors, mut shapes) = (0xCBF2_9CE4_8422_2325, 0xCBF2_9CE4_8422_2325);
        let mut last = (u64::MAX, 0);
        let mut ppm = format!("P6 {} {} 255\n", frame.width, frame.height).into_bytes();
        let write = self
            .pictures
            .as_ref()
            .filter(|(_, every)| self.frame % every == every - 1);
        for y in 0..frame.height {
            for pixel in frame.row(y).chunks_exact(frame.format.bytes_per_pixel()) {
                let [r, g, b] = rgb(frame.format, pixel);
                let color = u64::from(r >> 3) << 10 | u64::from(g >> 3) << 5 | u64::from(b >> 3);
                if color != last.0 {
                    let next = numbers.len() as u64;
                    last = (color, *numbers.entry(color).or_insert(next));
                }
                (colors, shapes) = (mix(colors, color), mix(shapes, last.1));
                if write.is_some() {
                    ppm.extend([r, g, b]);
                }
            }
        }
        let telling = numbers.len() > 1;
        self.print = Print {
            colors: telling.then_some(colors),
            shapes: telling.then_some(shapes),
        };
        if let Some((prefix, _)) = write {
            let path = format!("{}-{:05}.ppm", prefix.display(), self.frame);
            if let Err(error) = std::fs::write(&path, ppm) {
                eprintln!("{path}: {error}");
            }
        }
    }

    fn dupe(&mut self, _width: u32, _height: u32) {}
}

impl AudioSink for Recorder {
    fn samples(&mut self, interleaved: &[i16]) {
        self.samples += interleaved.len() / 2;
        if self.recording {
            self.energy += interleaved
                .iter()
                .map(|&s| f64::from(s).powi(2))
                .sum::<f64>();
            self.energy_samples += interleaved.len();
        }
    }
}

/// Presses Start and A in turn to get past title screens.
struct Buttons(usize);

impl InputSource for Buttons {
    fn poll(&mut self) {}

    fn state(&mut self, port: u32, device: u32, _index: u32, id: u32) -> i16 {
        let pressed = match self.0 % 120 {
            0..6 => 3,
            60..66 => 8,
            _ => return 0,
        };
        i16::from(port == 0 && device == 1 && id == pressed)
    }
}

struct Recording {
    name: String,
    prints: Vec<Print>,
    loudness: Vec<f64>,
    size: (u32, u32),
    sample_rate: f64,
    fps: f64,
    seconds_of_sound: f64,
    battery: Vec<u8>,
    state_size: usize,
    /// Frames per second with every frame drawn, and with frame skip.
    speeds: [f64; 2],
}

fn record(
    core: &Path,
    rom: &Path,
    frames: usize,
    options: &[(String, String)],
    pictures: Option<PathBuf>,
) -> Result<Recording, Failure> {
    // Not the user's folders: a core may write there.
    let scratch = std::env::temp_dir().join("nostyra-compare-cores");
    std::fs::create_dir_all(&scratch)?;
    let mut session = CoreSession::load(SessionConfig {
        core_path: core,
        rom_path: rom,
        system_dir: &scratch,
        save_dir: &scratch,
        rom_data: None,
        staging_dir: None,
        core_options: options,
        hw_render: None,
        keep_library_loaded: false,
        stage_content: false,
        rumble: false,
    })?;
    let mut out = Recorder {
        recording: true,
        pictures: pictures.map(|prefix| (prefix, (frames / PICTURES).max(1))),
        ..Recorder::default()
    };
    let mut sound = Recorder {
        recording: true,
        ..Recorder::default()
    };
    for frame in 0..frames {
        out.frame = frame;
        session.run_frame(&mut out, &mut sound, &mut Buttons(frame))?;
        out.prints.push(out.print);
        let count = std::mem::take(&mut sound.energy_samples).max(1);
        let energy = std::mem::take(&mut sound.energy);
        sound.loudness.push((energy / count as f64).sqrt());
    }
    let battery = session
        .save_ram_mut()
        .map_or(Vec::new(), |ram| ram.to_vec());
    let state = session.serialize()?;
    out.recording = false;
    let mut quiet = Recorder::default();
    let mut speeds = [0.0; 2];
    for (skip, speed) in [false, true].into_iter().zip(&mut speeds) {
        session.set_frame_skip(skip);
        for _ in 0..PASSES {
            session.unserialize(&state)?;
            let start = Instant::now();
            for frame in frames..2 * frames {
                session.run_frame(&mut out, &mut quiet, &mut Buttons(frame))?;
            }
            *speed = f64::max(*speed, frames as f64 / start.elapsed().as_secs_f64());
        }
    }
    let av = session.av_info();
    let info = session.core_info();
    Ok(Recording {
        name: format!("{} {}", info.name, info.version),
        prints: out.prints,
        loudness: sound.loudness,
        size: out.size,
        sample_rate: av.timing.sample_rate,
        fps: av.timing.fps,
        seconds_of_sound: sound.samples as f64 / av.timing.sample_rate,
        battery,
        state_size: state.len(),
        speeds,
    })
}

/// Pairs of frames that belong together if `b` runs `shift` frames behind.
fn pairs(a: usize, b: usize, shift: isize) -> impl Iterator<Item = (usize, usize)> {
    (0..a).filter_map(move |i| {
        let j = i.checked_add_signed(shift)?;
        (j < b).then_some((i, j))
    })
}

fn percent(part: usize, whole: usize) -> f64 {
    100.0 * part as f64 / whole.max(1) as f64
}

fn compare_pictures(a: &[Print], b: &[Print]) -> isize {
    let equal = |shift| {
        pairs(a.len(), b.len(), shift)
            .filter(|&(i, j)| a[i].shapes.is_some() && a[i].shapes == b[j].shapes)
            .count()
    };
    // The smallest shift among equals.
    let shift = (-MAX_SHIFT..=MAX_SHIFT)
        .max_by_key(|&shift| (equal(shift), -shift.abs()))
        .unwrap_or(0);
    let telling = |i: usize| a[i].shapes.is_some();
    let compared = pairs(a.len(), b.len(), shift)
        .filter(|&(i, _)| telling(i))
        .count();
    let colors = pairs(a.len(), b.len(), shift)
        .filter(|&(i, j)| telling(i) && a[i].colors == b[j].colors)
        .count();
    let near = pairs(a.len(), b.len(), shift)
        .filter(|&(i, j)| {
            let window = j.saturating_sub(NEAR)..(j + NEAR + 1).min(b.len());
            telling(i) && b[window].iter().any(|print| print.shapes == a[i].shapes)
        })
        .count();
    println!("pictures  second core {shift:+} frames; {compared} frames that are not blank");
    println!(
        "          same shapes {:.1} %, within {NEAR} frames {:.1} %; same colours, too: {:.1} %",
        percent(equal(shift), compared),
        percent(near, compared),
        percent(colors, compared)
    );
    shift
}

/// How well the loudness of both cores rises and falls together: 1 is perfect.
fn correlation(a: &[f64], b: &[f64], shift: isize) -> f64 {
    let pairs: Vec<(f64, f64)> = pairs(a.len(), b.len(), shift)
        .map(|(i, j)| (a[i], b[j]))
        .collect();
    let count = pairs.len().max(1) as f64;
    let mean_a = pairs.iter().map(|p| p.0).sum::<f64>() / count;
    let mean_b = pairs.iter().map(|p| p.1).sum::<f64>() / count;
    let sum = |f: &dyn Fn(f64, f64) -> f64| -> f64 {
        pairs.iter().map(|&(x, y)| f(x - mean_a, y - mean_b)).sum()
    };
    sum(&|x, y| x * y) / (sum(&|x, _| x * x) * sum(&|_, y| y * y)).sqrt()
}

fn main() -> Result<(), Failure> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = Vec::new();
    while let Some(at) = args.iter().position(|arg| arg == "--option") {
        let given = args.drain(at..(at + 2).min(args.len())).nth(1);
        let given = given.ok_or("--option needs <key>=<value>")?;
        let (key, value) = given
            .split_once('=')
            .ok_or("--option needs <key>=<value>")?;
        options.push((key.to_owned(), value.to_owned()));
    }
    let mut directory = None;
    if let Some(at) = args.iter().position(|arg| arg == "--pictures") {
        let given = args
            .drain(at..(at + 2).min(args.len()))
            .nth(1)
            .ok_or("--pictures needs a directory")?;
        std::fs::create_dir_all(&given)?;
        directory = Some(PathBuf::from(given));
    }
    let [first, second, rom, rest @ ..] = &args[..] else {
        return Err(
            "usage: compare_cores <core> <core> <rom> [frames] [--pictures <dir>] \
                    [--option <key>=<value>]..."
                .into(),
        );
    };
    let frames = rest.first().map_or(Ok(3000), |count| count.parse())?;
    // One after the other: a process can host one core at a time.
    let [a, b] = [(first, "first"), (second, "second")].map(|(core, prefix)| {
        let pictures = directory.as_ref().map(|directory| directory.join(prefix));
        record(Path::new(core), Path::new(rom), frames, &options, pictures)
    });
    let (a, b) = (a?, b?);
    for (place, core) in [("first ", &a), ("second", &b)] {
        println!("{place}    {}", core.name);
        println!(
            "          {}x{}, {:.3} fps, {:.0} Hz, {:.2} s of sound, state {} bytes",
            core.size.0,
            core.size.1,
            core.fps,
            core.sample_rate,
            core.seconds_of_sound,
            core.state_size
        );
    }
    let shift = compare_pictures(&a.prints, &b.prints);
    println!(
        "sound     loudness over time agrees to {:.3}",
        correlation(&a.loudness, &b.loudness, shift)
    );
    let differing = a
        .battery
        .iter()
        .zip(&b.battery)
        .filter(|(x, y)| x != y)
        .count();
    println!(
        "battery   {} and {} bytes, {differing} of the common ones differ",
        a.battery.len(),
        b.battery.len()
    );
    for (name, i) in [("drawn  ", 0), ("skipped", 1)] {
        println!(
            "{name}   {:.0} and {:.0} fps: the first is {:.2}x as fast",
            a.speeds[i],
            b.speeds[i],
            a.speeds[i] / b.speeds[i]
        );
    }
    Ok(())
}
