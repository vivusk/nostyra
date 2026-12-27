//! Decodes music in ATRAC3 or ATRAC3+ to samples of 16 bits, to compare with other decoders:
//! `atrac3 <file.at3> <samples.raw>`.

use std::error::Error;
use std::fs;

use nostyra_psp_libretro::atrac3::{Decoder, Format};
use nostyra_psp_libretro::atrac3plus::Decoder as PlusDecoder;

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let (Some(from), Some(to)) = (arguments.next(), arguments.next()) else {
        return Err("atrac3 <file.at3> <samples.raw>".into());
    };
    let file = fs::read(from)?;
    // The description of the format begins after "RIFF", a size, "WAVE", "fmt ", and a size.
    let half = |at: usize| u32::from(u16::from_le_bytes([file[at], file[at + 1]]));
    let format = Format {
        block: half(32),
        is_shared: half(22) == 2 && half(44) != 0,
        is_single: half(22) == 1,
    };
    let data = file.windows(4).position(|name| name == b"data");
    let data = &file[data.ok_or("no data")? + 8..];
    let is_plus = half(20) == 0xFFFE;
    let (mut decoder, mut plus) = (Decoder::default(), PlusDecoder::default());
    let (mut samples, mut damaged) = (Vec::new(), 0);
    for block in data.chunks_exact(format.block as usize) {
        let (result, block) = if is_plus {
            let (result, block) = plus.decode(format.is_single, block);
            (result, block.to_vec())
        } else {
            let (result, block) = decoder.decode(format, block);
            (result, block.to_vec())
        };
        damaged += u32::from(result.is_err());
        samples.extend(
            block
                .iter()
                .flatten()
                .flat_map(|sample| sample.to_le_bytes()),
        );
    }
    println!(
        "{format:?}, {} samples, {damaged} damaged blocks",
        samples.len() / 4
    );
    fs::write(to, samples)?;
    Ok(())
}
