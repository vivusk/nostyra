//! Decodes the pictures of a stream (H.264, annex B) and writes them one after the other as
//! planes, to compare them with those of another decoder.
//!
//! `cargo run --release -p nostyra-psp --example film -- <stream> [<file for the pictures>]`

use std::error::Error;
use std::io::Write;
use std::time::Instant;

use nostyra_psp_libretro::h264::{Decoder, Picture};

#[path = "../tests/h264/mod.rs"]
#[allow(dead_code)]
mod streams;

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let stream = std::fs::read(arguments.next().ok_or("which stream?")?)?;
    let mut to = arguments.next().map(std::fs::File::create).transpose()?;
    let mut decoder = Decoder::default();
    let (mut times, mut troubles) = (Vec::new(), 0);
    let (mut count, mut sum) = (0, streams::Sum::default());
    let mut keep = |picture: &Picture| {
        count += 1;
        sum.add(picture);
        let mut planes = picture.planes.iter();
        to.as_mut().map_or(Ok(()), |to| {
            planes.try_for_each(|plane| to.write_all(plane))
        })
    };
    for part in streams::pictures(&stream) {
        let start = Instant::now();
        let found = decoder.decode(part);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        if let Some(trouble) = found.trouble {
            troubles += 1;
            if troubles < 4 {
                println!("picture {}: {trouble:?}", times.len());
            }
        }
        if found.has_picture {
            keep(decoder.picture())?;
        }
    }
    if decoder.end() {
        keep(decoder.picture())?;
    }
    let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
    let most = times.into_iter().fold(0.0, f64::max);
    let size = decoder.picture().size.map(|size| 16 * size);
    println!(
        "{count} pictures of {size:?}, {troubles} troubles, {mean:.2} ms, at most {most:.2} ms, {:016x}",
        sum.0
    );
    Ok(())
}
