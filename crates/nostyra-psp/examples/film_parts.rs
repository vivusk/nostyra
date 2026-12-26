//! Takes a film apart, which is a file with packs of 2048 bytes: `film_parts <film> [pictures]`
//! prints how many pictures and pieces of sound there are, and writes the pictures' stream.

use nostyra_psp_libretro::packs::{Kind, Reader, PACK};

fn main() -> std::io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let film = std::fs::read(arguments.next().unwrap_or_default())?;
    let packs = (film.len() / PACK) as u32;
    let read = |number: u32| film[number as usize * PACK..][..PACK].to_vec();
    let mut pictures = Vec::new();
    for kind in [Kind::Picture, Kind::Sound] {
        let mut reader = Reader::default();
        let (mut count, mut most, mut wrong, mut last) = (0, 0, 0, None);
        while let Some(unit) = reader.next((kind, 0), packs, true, read) {
            count += 1;
            most = most.max(unit.bytes.len());
            let step = last.map(|last| unit.decoded.wrapping_sub(last));
            wrong += u32::from(step.is_some_and(|step| !matches!(step, 3003 | 4177..=4182)));
            last = Some(unit.decoded);
            if kind == Kind::Picture {
                pictures.extend(unit.bytes);
            }
        }
        println!("{kind:?}: {count}, at most {most} bytes, {wrong} times not as expected");
    }
    if let Some(to) = arguments.next() {
        std::fs::write(to, pictures)?;
    }
    Ok(())
}
