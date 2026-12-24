//! The compression of sound on discs (XA-ADPCM).

/// Samples in a unit.
pub const UNIT: usize = 28;

/// Unpacks one unit of a group of 128 bytes: 8 with 4 bits per sample, or 4 with 8.
/// `before` are the last sample and the one before it.
pub fn expand(group: &[u8; 128], unit: usize, is_wide: bool, before: &mut [i16; 2]) -> [i16; UNIT] {
    let header = group[4 + unit % 8];
    let shift = match header & 15 {
        shift @ 0..13 => shift,
        _ => 9,
    };
    let (new, old) = [(0, 0), (60, 0), (115, -52), (98, -55)][usize::from(header >> 4 & 3)];
    let [mut last, mut older] = before.map(i32::from);
    let samples = std::array::from_fn(|i| {
        let word = 16 + 4 * i;
        let bits = if is_wide {
            u16::from(group[word + unit % 4]) << 8
        } else {
            u16::from(group[word + unit / 2 % 4] >> (4 * (unit % 2))) << 12
        };
        let value = i32::from(bits as i16 >> shift) + ((last * new + older * old + 32) >> 6);
        older = last;
        last = value.clamp(-0x8000, 0x7FFF);
        last as i16
    });
    *before = [last as i16, older as i16];
    samples
}
