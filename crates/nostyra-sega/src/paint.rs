//! Colour numbers to pixels, for all video chips.

/// Looks up a line of colour numbers. Areas of one colour are common enough to look at
/// eight pixels at once first. `COLORS` is a power of two.
#[inline]
pub fn paint<const COLORS: usize>(numbers: &[u8], palette: &[u32; COLORS], out: &mut [u32]) {
    let color = |number: u8| palette[usize::from(number) % COLORS];
    let pixels = out.as_chunks_mut::<8>().0;
    for (pixels, numbers) in pixels.iter_mut().zip(numbers.as_chunks::<8>().0) {
        let all = u64::from_le_bytes(*numbers);
        if all == all.rotate_left(8) {
            pixels.fill(color(numbers[0]));
        } else {
            *pixels = numbers.map(color);
        }
    }
}
