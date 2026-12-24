//! Buttons as libretro numbers them.

pub const PAD_B: u16 = 1 << 0;
pub const PAD_Y: u16 = 1 << 1;
pub const PAD_SELECT: u16 = 1 << 2;
pub const PAD_START: u16 = 1 << 3;
pub const PAD_UP: u16 = 1 << 4;
pub const PAD_DOWN: u16 = 1 << 5;
pub const PAD_LEFT: u16 = 1 << 6;
pub const PAD_RIGHT: u16 = 1 << 7;
pub const PAD_A: u16 = 1 << 8;
pub const PAD_X: u16 = 1 << 9;
pub const PAD_L: u16 = 1 << 10;
pub const PAD_R: u16 = 1 << 11;

/// Moves pressed buttons to other bits.
pub fn remap(pad: u16, places: &[(u16, u8)]) -> u8 {
    places
        .iter()
        .filter(|(button, _)| pad & button != 0)
        .fold(0, |bits, (_, bit)| bits | bit)
}
