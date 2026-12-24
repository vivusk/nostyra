//! Which console a file is for.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Sg1000,
    Sms,
    GameGear,
    MegaDrive,
}

impl System {
    /// By file extension, as Genesis Plus GX does: everything unknown is a Mega Drive game.
    pub fn of_file(path: Option<&str>) -> Self {
        let extension = path
            .and_then(|path| Path::new(path).extension()?.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "sg" => Self::Sg1000,
            "sms" => Self::Sms,
            "gg" => Self::GameGear,
            _ => Self::MegaDrive,
        }
    }

    /// Names the system in a save state.
    pub fn tag(self) -> [u8; 8] {
        *match self {
            Self::Sg1000 => b"NOSTSG1K",
            Self::Sms => b"NOSTSMS_",
            Self::GameGear => b"NOSTGGEA",
            Self::MegaDrive => b"NOSTMEGA",
        }
    }
}
