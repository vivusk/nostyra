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
/// MARIA delays the colour carrier a little more for each hue than TIA.
const MARIA_FIRST: f64 = 164.0;
const MARIA_STEP: f64 = 27.0;
const MARIA_SATURATION: f64 = 0.3;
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
    colored(0.16 + 0.75 * step, SATURATION, angle)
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
    colored(0.13 + 0.80 * step, SATURATION, angle)
}

fn colored(brightness: f64, saturation: f64, angle: f64) -> u32 {
    let (red, blue) = angle.to_radians().sin_cos();
    rgb(brightness, saturation * blue, saturation * red)
}

pub fn ntsc() -> [u32; 128] {
    std::array::from_fn(|i| ntsc_color(i >> 3, (i & 7) as f64 / 7.0))
}

pub fn pal() -> [u32; 128] {
    std::array::from_fn(|i| pal_color(i >> 3, (i & 7) as f64 / 7.0))
}

/// MARIA's colours: hues in the order of TIA's NTSC ones, with 16 steps of brightness each.
/// On PAL consoles each has the number after.
pub fn maria(is_pal: bool) -> [u32; 256] {
    std::array::from_fn(|i| {
        let step = (i & 15) as f64 / 15.0;
        match i >> 4 {
            0 => rgb(step.powf(0.85), 0.0, 0.0),
            hue => {
                let place = hue as f64 - if is_pal { 2.0 } else { 1.0 };
                let angle = MARIA_FIRST - MARIA_STEP * place;
                colored(0.06 + 0.92 * step, MARIA_SATURATION, angle)
            }
        }
    })
}

/// Whether collectors' names say that a game is for PAL televisions. Only the file's name
/// counts: folders are for many games.
pub fn is_pal_name(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_name_says_what_television_a_game_is_for() {
        assert!(is_pal_name("/roms/Combat (Europe).a26"));
        assert!(is_pal_name("Combat (PAL).a26"));
        for path in [
            "/roms/2600 (PAL + NTSC)/Combat (USA).a26",
            "C:\\roms\\(E)\\Combat (USA).a26",
            "Combat.a26",
        ] {
            assert!(!is_pal_name(path), "{path}");
        }
    }

    #[test]
    fn pal_consoles_have_each_hue_one_number_later() {
        let (ntsc, pal) = (maria(false), maria(true));
        assert_eq!(ntsc[0x10..0xF0], pal[0x20..]);
        assert_eq!(ntsc[..0x10], pal[..0x10]);
        assert_eq!((ntsc[0], ntsc[0x0F]), (0, 0xFF_FFFF));
    }
}
