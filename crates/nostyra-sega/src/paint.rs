//! Colour numbers to pixels, for all video chips.

/// Colour numbers a line may have.
pub const COLORS: usize = 0x80;

/// Looks up a line of colour numbers. Areas of one colour are common enough to look at
/// eight pixels at once first.
#[inline]
pub fn paint(numbers: &[u8], palette: &[u32; COLORS], out: &mut [u32]) {
    let color = |number: u8| palette[usize::from(number) % COLORS];
    for (pixels, numbers) in out.chunks_exact_mut(8).zip(numbers.as_chunks::<8>().0) {
        let all = u64::from_le_bytes(*numbers);
        if all == all.rotate_left(8) {
            pixels.fill(color(numbers[0]));
        } else {
            for (pixel, &number) in pixels.iter_mut().zip(numbers) {
                *pixel = color(number);
            }
        }
    }
}
