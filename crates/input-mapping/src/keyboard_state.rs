//! Keyboard half of the joypad input: the bound keys currently held. Masks are
//! derived from the held set at poll time (not toggled per event), so two keys
//! on one button, or one key on two buttons, release correctly.

use winit::keyboard::KeyCode;

use crate::input_bindings::InputBindings;
use crate::runner_hotkeys::RunnerHotkey;
use crate::turbo_button::{turbo_pressed, TURBO_HALF_PERIOD_FRAMES};

/// Held game keys and held hold-hotkey keys (fast-forward / rewind).
#[derive(Debug, Default)]
pub(crate) struct KeyboardState {
    held: Vec<(KeyCode, u64)>,
    shift_started_at: Option<u64>,
    right_shift_used: bool,
    right_shift_released_at: Option<u64>,
}

fn is_shift(key: KeyCode) -> bool {
    matches!(key, KeyCode::ShiftLeft | KeyCode::ShiftRight)
}

impl KeyboardState {
    /// Tracks a key press / release; true if the key is the joypad's (a game
    /// key or a hold hotkey). Both Shift keys are tracked even without bindings.
    pub fn on_key(
        &mut self,
        bindings: &InputBindings,
        key: KeyCode,
        pressed: bool,
        frame: u64,
    ) -> bool {
        let hold = bindings.key_hotkey(key).is_some_and(RunnerHotkey::is_hold);
        let consumed = hold || bindings.is_game_key(key);
        if !consumed && !is_shift(key) {
            return false;
        }
        let position = self.held.iter().position(|(held, _)| *held == key);
        if pressed && position.is_none() {
            self.held.push((key, frame));
            if is_shift(key) {
                self.shift_started_at.get_or_insert(frame);
            }
            if self
                .held
                .iter()
                .any(|(held, _)| *held == KeyCode::ShiftRight)
            {
                self.right_shift_used |= self
                    .held
                    .iter()
                    .any(|(held, _)| !is_shift(*held) && bindings.is_game_key(*held));
            }
        } else if let (false, Some(index)) = (pressed, position) {
            self.held.swap_remove(index);
            if key == KeyCode::ShiftRight && !std::mem::take(&mut self.right_shift_used) {
                self.right_shift_released_at = Some(frame);
            }
            if is_shift(key) && !self.held.iter().any(|(held, _)| is_shift(*held)) {
                self.shift_started_at = None;
            }
        }
        consumed
    }

    /// Forgets every held key (focus lost or menu opened: no key-up will come).
    pub fn release_all(&mut self) {
        self.held.clear();
        self.shift_started_at = None;
        self.right_shift_used = false;
        self.right_shift_released_at = None;
    }

    /// Port-1 buttons and stick directions. Each turbo key starts its pulse
    /// when both it and either Shift are held, in either order. Right Shift's
    /// binding is emitted on release only if it was never used for turbo.
    pub fn game_inputs(&self, bindings: &InputBindings, frame: u64) -> (u16, u8) {
        let shift_frames = self.shift_started_at.map(|start| frame.wrapping_sub(start));
        let mut buttons = 0;
        let mut sticks = 0;
        if self
            .right_shift_released_at
            .is_some_and(|start| frame.wrapping_sub(start) < TURBO_HALF_PERIOD_FRAMES)
        {
            buttons |= bindings.key_mask(KeyCode::ShiftRight);
            sticks |= bindings.key_sticks(KeyCode::ShiftRight);
        }
        for &(key, start) in &self.held {
            if key == KeyCode::ShiftRight
                || (key != KeyCode::ShiftLeft
                    && shift_frames
                        .is_some_and(|shift| !turbo_pressed(shift.min(frame.wrapping_sub(start)))))
            {
                continue;
            }
            buttons |= bindings.key_mask(key);
            sticks |= bindings.key_sticks(key);
        }
        (buttons, sticks)
    }

    /// Whether a key bound to `hotkey` is held (hold hotkeys).
    pub fn hotkey_held(&self, bindings: &InputBindings, hotkey: RunnerHotkey) -> bool {
        self.held
            .iter()
            .any(|(key, _)| bindings.key_hotkey(*key) == Some(hotkey))
    }
}

#[cfg(test)]
mod tests {
    use config_layers::InputConfig;

    use super::*;
    use crate::joypad_state_snapshot::JoypadButton;

    #[test]
    fn two_keys_on_one_button_release_independently() {
        let mut config = InputConfig::default();
        config
            .keyboard
            .insert("b".into(), vec!["KeyZ".into(), "KeyO".into()]);
        let (bindings, _) = InputBindings::from_config(&config, None);
        let mut keys = KeyboardState::default();
        assert!(keys.on_key(&bindings, KeyCode::KeyZ, true, 0));
        assert!(keys.on_key(&bindings, KeyCode::KeyO, true, 0));
        assert!(keys.on_key(&bindings, KeyCode::KeyZ, false, 0));
        assert_eq!(
            keys.game_inputs(&bindings, 0).0,
            JoypadButton::B.mask(),
            "O still holds B"
        );
        keys.on_key(&bindings, KeyCode::KeyO, false, 0);
        assert_eq!(keys.game_inputs(&bindings, 0).0, 0);
    }

    #[test]
    fn stick_action_keys_are_game_keys_that_hold_directions() {
        use crate::analog_stick_input::StickDirection;
        let (bindings, _) = InputBindings::from_config(&InputConfig::default(), None);
        let mut keys = KeyboardState::default();
        assert!(
            keys.on_key(&bindings, KeyCode::KeyL, true, 0),
            "lstick_right"
        );
        assert!(keys.on_key(&bindings, KeyCode::KeyT, true, 0), "rstick_up");
        let held = StickDirection::LeftRight.mask() | StickDirection::RightUp.mask();
        assert_eq!(keys.game_inputs(&bindings, 0).1, held);
        assert_eq!(keys.game_inputs(&bindings, 0).0, 0, "no RetroPad button");
        keys.on_key(&bindings, KeyCode::KeyL, false, 0);
        assert_eq!(
            keys.game_inputs(&bindings, 0).1,
            StickDirection::RightUp.mask()
        );
    }

    #[test]
    fn left_shift_repeats_game_keys_until_the_chord_is_released() {
        let (bindings, _) = InputBindings::from_config(&InputConfig::default(), None);
        let mut keys = KeyboardState::default();
        let b = JoypadButton::B.mask();

        keys.on_key(&bindings, KeyCode::ShiftLeft, true, 8);
        keys.on_key(&bindings, KeyCode::KeyZ, true, 12);
        keys.on_key(&bindings, KeyCode::KeyZ, true, 14); // OS repeat
        let pattern: Vec<_> = (12..24)
            .map(|frame| keys.game_inputs(&bindings, frame).0)
            .collect();
        assert_eq!(pattern, [b, b, b, 0, 0, 0, b, b, b, 0, 0, 0]);

        keys.on_key(&bindings, KeyCode::KeyZ, false, 24);
        assert_eq!(keys.game_inputs(&bindings, 24).0, 0);
        keys.on_key(&bindings, KeyCode::KeyZ, true, 25);
        assert_eq!(keys.game_inputs(&bindings, 25).0, b);
        keys.on_key(&bindings, KeyCode::ShiftLeft, false, 28);
        assert_eq!(keys.game_inputs(&bindings, 28).0, b);

        keys.on_key(&bindings, KeyCode::ShiftLeft, true, 30);
        assert_eq!(keys.game_inputs(&bindings, 32).0, b);
        assert_eq!(keys.game_inputs(&bindings, 33).0, 0);
        keys.release_all();
        keys.on_key(&bindings, KeyCode::KeyZ, true, 34);
        assert_eq!(keys.game_inputs(&bindings, 37).0, b);
    }

    #[test]
    fn right_shift_alone_sends_select_on_release() {
        let (bindings, _) = InputBindings::from_config(&InputConfig::default(), None);
        let mut keys = KeyboardState::default();
        let select = JoypadButton::Select.mask();

        keys.on_key(&bindings, KeyCode::ShiftRight, true, 0);
        assert_eq!(keys.game_inputs(&bindings, 10).0, 0);
        keys.on_key(&bindings, KeyCode::ShiftRight, false, 11);
        assert_eq!(keys.game_inputs(&bindings, 11).0, select);
        assert_eq!(keys.game_inputs(&bindings, 13).0, select);
        assert_eq!(keys.game_inputs(&bindings, 14).0, 0);

        keys.on_key(&bindings, KeyCode::ShiftRight, true, 15);
        keys.release_all();
        keys.on_key(&bindings, KeyCode::ShiftRight, false, 16);
        assert_eq!(keys.game_inputs(&bindings, 16).0, 0);
    }

    #[test]
    fn right_shift_chord_repeats_each_key_without_sending_select() {
        use crate::analog_stick_input::StickDirection;

        let (bindings, _) = InputBindings::from_config(&InputConfig::default(), None);
        let mut keys = KeyboardState::default();
        let b = JoypadButton::B.mask();
        let right = StickDirection::LeftRight.mask();

        keys.on_key(&bindings, KeyCode::KeyZ, true, 0);
        keys.on_key(&bindings, KeyCode::ShiftRight, true, 5);
        assert_eq!(keys.game_inputs(&bindings, 5), (b, 0));
        keys.on_key(&bindings, KeyCode::KeyL, true, 8);
        assert_eq!(keys.game_inputs(&bindings, 8), (0, right));
        assert_eq!(keys.game_inputs(&bindings, 11), (b, 0));
        keys.on_key(&bindings, KeyCode::KeyZ, false, 12);
        keys.on_key(&bindings, KeyCode::KeyL, false, 12);
        keys.on_key(&bindings, KeyCode::ShiftRight, false, 13);
        assert_eq!(keys.game_inputs(&bindings, 13), (0, 0));
    }

    #[test]
    fn either_shift_keeps_the_same_turbo_phase_when_the_other_is_released() {
        let (bindings, _) = InputBindings::from_config(&InputConfig::default(), None);
        let mut keys = KeyboardState::default();
        let b = JoypadButton::B.mask();

        keys.on_key(&bindings, KeyCode::ShiftRight, true, 0);
        keys.on_key(&bindings, KeyCode::KeyZ, true, 1);
        keys.on_key(&bindings, KeyCode::ShiftLeft, true, 4);
        assert_eq!(keys.game_inputs(&bindings, 4).0, 0);
        keys.on_key(&bindings, KeyCode::ShiftRight, false, 5);
        assert_eq!(keys.game_inputs(&bindings, 5).0, 0);
        assert_eq!(keys.game_inputs(&bindings, 7).0, b);
        keys.on_key(&bindings, KeyCode::ShiftLeft, false, 10);
        assert_eq!(keys.game_inputs(&bindings, 10).0, b);
    }

    #[test]
    fn hold_keys_come_from_config_and_press_hotkeys_pass_through() {
        let mut config = InputConfig::default();
        config
            .hotkeys_keyboard
            .insert("fast_forward_hold".into(), vec!["Tab".into()]);
        let (bindings, _) = InputBindings::from_config(&config, None);
        let mut keys = KeyboardState::default();
        let ff = RunnerHotkey::FastForwardHold;
        assert!(
            !keys.on_key(&bindings, KeyCode::Backquote, true, 0),
            "old FF key"
        );
        assert!(keys.on_key(&bindings, KeyCode::Tab, true, 0));
        assert!(keys.hotkey_held(&bindings, ff));
        assert_eq!(
            keys.game_inputs(&bindings, 0).0,
            0,
            "hold keys never reach the core"
        );
        assert!(
            !keys.on_key(&bindings, KeyCode::F1, true, 0),
            "save_state is a press hotkey"
        );
        assert!(!keys.on_key(&bindings, KeyCode::Escape, true, 0));
        keys.release_all();
        assert!(!keys.hotkey_held(&bindings, ff));
    }
}
