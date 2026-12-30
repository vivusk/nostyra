//! Core options that the player may set, and the switch that folds a console: what the pause
//! menu offers for a core beyond the settings every core has.

/// One core option in the pause menu's Options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerOption {
    /// libretro option key.
    pub key: &'static str,
    /// Row label.
    pub label: &'static str,
    /// `(value, label)`; the first is what the core does by itself.
    pub values: &'static [(&'static str, &'static str)],
    /// The core takes a new value while the game runs, not only at its start.
    pub live: bool,
    /// The only one of the core's systems that has it (`None`: they all do).
    pub only_on: Option<&'static str>,
    /// Dotted key of the setting that this option is, instead of a key of its own under
    /// `core_options`.
    pub setting: Option<&'static str>,
}

impl PlayerOption {
    /// Index of `value` (`None` or one that is not offered: the core's own choice).
    pub fn position(&self, value: Option<&str>) -> usize {
        let mut values = self.values.iter();
        value
            .and_then(|value| values.position(|(offered, _)| *offered == value))
            .unwrap_or(0)
    }
}

/// The option that folds the console. It is no setting: a game starts with the lid open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LidSwitch {
    pub key: &'static str,
    pub open: &'static str,
    pub closed: &'static str,
}

impl LidSwitch {
    pub fn value(&self, closed: bool) -> &'static str {
        if closed {
            self.closed
        } else {
            self.open
        }
    }
}
