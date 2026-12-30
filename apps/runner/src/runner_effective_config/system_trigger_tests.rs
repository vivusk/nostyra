//! Runner resolve path (layers → conflicts → bindings) per system: a PlayStation
//! session maps the left trigger to RetroPad L2 (id 12), as does N64 (Z, plus the
//! stick keys), an SNES session keeps it on rewind; pristine configs warn about
//! nothing. Two cores of one system: each gets the actions it knows.

use std::path::Path;

use config_layers::ConfigLayerPaths;
use input_mapping::{GamepadInput, JoypadButton, RunnerHotkey, StickDirection};
use system_catalog::{
    CoreSpec, SystemSpec, MUPEN64PLUS_NEXT, NINTENDO_64, NOSTYRA_PSX, PCSX_REARMED, PSX, SNES,
    SNES9X,
};
use winit::keyboard::KeyCode;

use super::{CliOverrides, EffectiveConfig};

fn session_config(root: &Path, system: &SystemSpec, core: &'static CoreSpec) -> EffectiveConfig {
    let layers = ConfigLayerPaths::new(root, system.id, core.id, Path::new("roms/Game.bin"), "");
    EffectiveConfig::from_layers(layers, CliOverrides::default(), (system, core))
}

#[test]
fn left_trigger_is_l2_on_ps1_and_rewind_on_snes() {
    let temp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let lt = GamepadInput::LeftTrigger;

    let psx = session_config(temp.path(), &PSX, &PCSX_REARMED);
    let (bindings, warnings) = psx.bindings();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        bindings.pad_mask(|input| input == lt),
        JoypadButton::L2.mask()
    );
    assert_eq!(JoypadButton::L2 as u8, 12);
    assert_eq!(bindings.pad_hotkey(lt), None);

    let snes = session_config(temp.path(), &SNES, &SNES9X);
    let (bindings, warnings) = snes.bindings();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(bindings.pad_mask(|input| input == lt), 0);
    assert_eq!(bindings.pad_hotkey(lt), Some(RunnerHotkey::RewindHold));
}

#[test]
fn n64_left_trigger_is_z_and_stick_keys_reach_the_core() {
    let temp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let lt = GamepadInput::LeftTrigger;
    let n64 = session_config(temp.path(), &NINTENDO_64, &MUPEN64PLUS_NEXT);
    let (bindings, warnings) = n64.bindings();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        bindings.pad_mask(|input| input == lt),
        JoypadButton::L2.mask()
    );
    assert_eq!(bindings.pad_hotkey(lt), None, "rewind yields LT to Z");
    assert_eq!(
        bindings.key_sticks(KeyCode::KeyL),
        StickDirection::LeftRight.mask()
    );
    assert_eq!(
        bindings.key_sticks(KeyCode::KeyT),
        StickDirection::RightUp.mask()
    );

    let snes = session_config(temp.path(), &SNES, &SNES9X);
    let (bindings, _) = snes.bindings();
    assert_eq!(bindings.key_sticks(KeyCode::KeyL), 0, "no sticks on SNES");
}

/// L3 / R3 and the sticks are our PS1 core's: PCSX ReARMed plays as before, also with a
/// hold hotkey on a stick click, though the settings show one list for the system.
#[test]
fn stick_actions_reach_only_the_core_that_knows_them() {
    let temp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let click = GamepadInput::Button(sdl3::gamepad::Button::LeftStick);
    let ours = session_config(temp.path(), &PSX, &NOSTYRA_PSX);
    let theirs = session_config(temp.path(), &PSX, &PCSX_REARMED);
    let held = |config: &EffectiveConfig| {
        let (bindings, warnings) = config.bindings();
        assert!(warnings.is_empty(), "{warnings:?}");
        let clicked = bindings.pad_mask(|input| input == click);
        (clicked, bindings.key_sticks(KeyCode::KeyL))
    };
    let right = StickDirection::LeftRight.mask();
    assert_eq!(held(&ours), (JoypadButton::L3.mask(), right));
    assert_eq!(held(&theirs), (0, 0));
    assert_eq!(ours.resolved().input, theirs.resolved().input, "one view");

    let global = config_layers::global_config_path(temp.path());
    let on_click = config_layers::Value::from(vec!["left_stick"]);
    config_layers::set_layer_value(&global, "hotkeys_gamepad.rewind_hold", Some(on_click))
        .unwrap_or_else(|e| panic!("{e}"));
    let hotkey = |core| {
        let config = session_config(temp.path(), &PSX, core);
        let shown = config.resolved().input.hotkeys_gamepad["rewind_hold"].len();
        (config.bindings().0.pad_hotkey(click), shown)
    };
    assert_eq!(hotkey(&PCSX_REARMED), (Some(RunnerHotkey::RewindHold), 1));
    assert_eq!(hotkey(&NOSTYRA_PSX), (None, 0), "the game's button wins");
}
