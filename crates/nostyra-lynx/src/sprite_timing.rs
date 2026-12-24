//! How long the sprite engine takes, in ticks.
//!
//! Suzy's stages overlap: reading and unpacking the source, building pixels, and the memory
//! traffic for picture and collisions run at once, so a line takes as long as the slowest.
//! Nobody has published a diagram of the chip; the numbers were fitted to times that others
//! measured on real consoles (the "lynx-tests" programs and the guide that comes with them).

pub const LIST_END: i64 = 5;
pub const SKIPPED_BLOCK: i64 = 21;
pub const BLOCK: i64 = 66;
pub const BLOCK_SIZES: i64 = 8;
pub const BLOCK_PALETTE: i64 = 8;
pub const QUADRANT: i64 = 20;
/// A line of source data that leaves nothing after scaling.
pub const EMPTY_LINE: i64 = 20;
/// A line on the screen that the engine gives up on at once.
pub const CLIPPED_ROW: i64 = 46;
/// The same in a quadrant that lies above or below the screen and leads away from it.
pub const ROW_MOVING_AWAY: i64 = 2;
pub const STRETCHED: i64 = 8;
pub const TILTED: i64 = 18;
pub const SPRITE_END: i64 = 2;
pub const DEPOSITORY: i64 = 5;

/// From SPRGO to the first block.
pub const START: i64 = 32;

/// A line on the screen without what depends on its content; less if it leaves the screen,
/// where nothing has to be brought to an end.
const ROW: usize = 72;
const CUT_ROW: usize = 70;

/// What there was to do for one line on the screen.
#[derive(Default)]
pub struct RowWork {
    /// Source pens until the edge of the screen, and in the whole line.
    pub pens: usize,
    pub all_pens: usize,
    pub packets: usize,
    pub bytes: usize,
    pub outputs: usize,
    /// Bytes of the picture that had to be read first to keep one of their pixels.
    pub merged: usize,
    /// Bytes that were exclusive-ored.
    pub combined: usize,
    /// Groups of eight pixels in the collision buffer that were read or written, and those
    /// where both happened.
    pub groups: usize,
    pub changed_groups: usize,
}

impl RowWork {
    pub fn time(&self) -> i64 {
        let cut = self.pens < self.all_pens;
        let part = |amount: usize| {
            if cut {
                (amount * self.pens).div_ceil(self.all_pens)
            } else {
                amount
            }
        };
        let packed = self.packets > 0;
        let mut source = 2 * self.pens;
        if packed {
            source += 2 + 5 * part(self.packets) / 2;
        }
        let build = 2 * self.outputs;
        // The first four bytes are read while other things are still being prepared.
        let refills = part(self.bytes).div_ceil(4).saturating_sub(1);
        let mut memory = 5 * self.outputs / 4
            + 2 * self.merged
            + if packed { 20 } else { 21 } * refills / 2
            + 10 * self.groups
            + 8 * self.changed_groups;
        if self.groups > 0 {
            memory += 5;
        }
        let mut after = 2 * self.combined;
        if self.combined > 0 {
            after += 4;
        }
        let row = if cut { CUT_ROW } else { ROW };
        (row + source.max(build).max(memory) + after) as i64
    }
}
