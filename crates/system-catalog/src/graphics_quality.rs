//! The setting "Graphics" (`video.graphics`): what `low` and `high` mean for a core. Most
//! cores have but one picture.

use crate::{CoreSpec, NOSTYRA_GAMECUBE};

/// Dotted key of the setting.
pub const GRAPHICS_SETTING: &str = "video.graphics";
/// The value for phones and browsers too; `high` is for computers.
pub const GRAPHICS_LOW: &str = "low";
const GRAPHICS_HIGH: &str = "high";

pub(crate) const RESOLUTION_OPTION: &str = "nostyra_gamecube_resolution";

/// The option of `core` that brings `graphics` about, and its value; `None` where the setting
/// changes nothing.
pub fn graphics_option(core: &CoreSpec, graphics: &str) -> Option<(&'static str, &'static str)> {
    if core.id == NOSTYRA_GAMECUBE.id {
        return (graphics == GRAPHICS_HIGH).then_some((RESOLUTION_OPTION, "2x"));
    }
    let mut options = core.player_options.iter();
    let option = options.find(|option| option.setting == Some(GRAPHICS_SETTING))?;
    let mut values = option.values.iter();
    let (value, _) = values.find(|(value, _)| *value == graphics)?;
    Some((option.key, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NOSTYRA_PS2, NOSTYRA_SNES, PCEE2};

    #[test]
    fn a_core_gets_only_what_it_offers() {
        let ps2 = "nostyra_ps2_graphics";
        assert_eq!(graphics_option(&NOSTYRA_PS2, "low"), Some((ps2, "low")));
        assert_eq!(
            graphics_option(&NOSTYRA_PS2, "normal"),
            Some((ps2, "normal"))
        );
        assert_eq!(graphics_option(&NOSTYRA_PS2, "high"), None);
        let sharper = graphics_option(&NOSTYRA_GAMECUBE, "high");
        assert_eq!(sharper, Some((RESOLUTION_OPTION, "2x")));
        let mut options = NOSTYRA_GAMECUBE.player_options.iter();
        let resolution = options.find(|option| option.key == RESOLUTION_OPTION);
        assert!(resolution.is_some_and(|o| o.values.iter().any(|(value, _)| *value == "2x")));
        assert_eq!(graphics_option(&NOSTYRA_GAMECUBE, "low"), None);
        for core in [&NOSTYRA_SNES, &PCEE2] {
            assert_eq!(graphics_option(core, "low"), None);
        }
    }
}
