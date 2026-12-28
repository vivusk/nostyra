//! What a game screen has beside a RetroPad: the pen of the Nintendo DS, the lid of its
//! console, the four C buttons of the Nintendo 64, and where and how a player holds a Wii
//! Remote. Independent of the platform.

use system_catalog::{touch_rect, CoreSpec, LidSwitch, TouchScreenRule, WII_CONTROLS_OPTION};

/// The game screen sends C up, down, left and right in these bits, above those of a RetroPad.
const C_BUTTONS: [(u32, usize, i16); 4] = [
    (1 << 16, 3, -i16::MAX),
    (1 << 17, 3, i16::MAX),
    (1 << 18, 2, -i16::MAX),
    (1 << 19, 2, i16::MAX),
];

/// The C buttons are the right stick of a RetroPad. While one of them is down, it takes the
/// place of that stick on a real pad.
pub fn sticks_with_c_buttons(buttons: u32, mut sticks: [i16; 4]) -> [i16; 4] {
    if C_BUTTONS.iter().any(|(bit, ..)| buttons & bit != 0) {
        sticks[2..].fill(0);
    }
    for (bit, axis, value) in C_BUTTONS {
        if buttons & bit != 0 {
            sticks[axis] += value;
        }
    }
    sticks
}

fn touch_screen(core: &CoreSpec) -> Option<TouchScreenRule> {
    let mut systems = core.systems.iter();
    systems.find_map(|id| system_catalog::system(id)?.touch_screen)
}

/// Where the pen is for the core. `at`: a pixel of the touch screen, which lies somewhere in
/// the core's picture of `size` pixels; one outside goes to the edge. `None` without such a
/// screen.
pub fn pen_pointer(core: &CoreSpec, at: [i32; 2], size: [u32; 2]) -> Option<[i16; 2]> {
    let rect = touch_rect(touch_screen(core)?, size[0], size[1]);
    let pointer = |at: i32, first: f32, last: f32, size: u32| {
        let size = f64::from(size.max(1));
        let (first, last) = (f64::from(first) * size, f64::from(last) * size);
        // The middle of the pixel: the core rounds down.
        let middle = (first + f64::from(at) + 0.5).clamp(first + 0.5, last - 0.5);
        ((middle / size * 2.0 - 1.0) * f64::from(i16::MAX)).round() as i16
    };
    Some([
        pointer(at[0], rect.left, rect.right, size[0]),
        pointer(at[1], rect.top, rect.bottom, size[1]),
    ])
}

/// The option that folds the console, or unfolds it, while it runs.
pub fn lid_option(core: &CoreSpec, closed: bool) -> Option<(&'static str, &'static str)> {
    let lid: LidSwitch = core.lid?;
    Some((lid.key, lid.value(closed)))
}

/// The option that says how the player holds a Wii Remote, and the way at `index` in the list
/// that the core offers: with a Nunchuk, alone, sideways, or a GameCube controller instead.
pub fn grip_option(core: &CoreSpec, index: usize) -> Option<(&'static str, &'static str)> {
    let mut options = core.player_options.iter();
    let option = options.find(|option| option.key == WII_CONTROLS_OPTION)?;
    Some((option.key, option.values.get(index)?.0))
}

#[cfg(test)]
#[path = "mobile_touch_controls_tests.rs"]
mod tests;
