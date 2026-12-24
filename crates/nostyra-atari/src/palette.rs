//! Colours, worked out from how the consoles make them: 16 hues at different phases of the
//! colour carrier, and 8 steps of brightness.

/// Hue 1 is at this angle of the colour circle, where blue is at 0 and red at 90 degrees. The
/// others follow in steps over red, blue and green, so that hue 15 almost meets hue 1 again.
const NTSC_FIRST: f64 = 170.0;
const NTSC_STEP: f64 = 26.5;
/// PAL's even hues go the same way, its odd ones the other way round the circle.
const PAL_EVEN: f64 = 156.0;
const PAL_ODD: f64 = 210.0;
const PAL_STEP: f64 = 27.5;
const SATURATION: f64 = 0.25;

fn rgb(y: f64, u: f64, v: f64) -> u32 {
    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    let red = channel(y + 1.140 * v);
    let green = channel(y - 0.395 * u - 0.581 * v);
    let blue = channel(y + 2.032 * u);
    red << 16 | green << 8 | blue
}

/// NTSC colour `hue`, with `step` from 0 to 1.
pub fn ntsc_color(hue: usize, step: f64) -> u32 {
    if hue == 0 {
        return rgb(0.92 * step.powf(0.7), 0.0, 0.0);
    }
    let angle = NTSC_FIRST - NTSC_STEP * (hue - 1) as f64;
    colored(0.16 + 0.75 * step, angle)
}

/// PAL colour. The first and the last two hues are grey.
pub fn pal_color(hue: usize, step: f64) -> u32 {
    if !(2..14).contains(&hue) {
        return rgb(0.03 + 0.87 * step, 0.0, 0.0);
    }
    let place = (hue / 2 - 1) as f64;
    let angle = if hue.is_multiple_of(2) {
        PAL_EVEN - PAL_STEP * place
    } else {
        PAL_ODD + PAL_STEP * place
    };
    colored(0.13 + 0.80 * step, angle)
}

fn colored(brightness: f64, angle: f64) -> u32 {
    let (red, blue) = angle.to_radians().sin_cos();
    rgb(brightness, SATURATION * blue, SATURATION * red)
}

pub fn ntsc() -> [u32; 128] {
    std::array::from_fn(|i| ntsc_color(i >> 3, (i & 7) as f64 / 7.0))
}

pub fn pal() -> [u32; 128] {
    std::array::from_fn(|i| pal_color(i >> 3, (i & 7) as f64 / 7.0))
}

/// MARIA's colours: the same hues with 16 steps of brightness each.
pub fn maria(is_pal: bool) -> [u32; 256] {
    std::array::from_fn(|i| {
        let step = (i & 15) as f64 / 15.0;
        if is_pal {
            pal_color(i >> 4, step)
        } else {
            ntsc_color(i >> 4, step)
        }
    })
}

/// Whether collectors' names say that a game is for PAL televisions.
pub fn is_pal_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "(pal",
        "(europe",
        "(e)",
        "(germany",
        "(france",
        "(australia",
        "[pal",
    ]
    .iter()
    .any(|tag| name.contains(tag))
}
