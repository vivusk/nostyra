//! The cores we write ourselves (`crates/nostyra-*`): built and shipped with the app,
//! offered beside the default core of each system they play. Adding one is one
//! [`CoreSpec`] here plus its place in `CORES`.

use crate::core_spec_types::{CoreSource, CoreSpec, CORE_DEFAULTS};

/// What all our own cores share. Their states keep names of their own beside the
/// default core's (`ipc_protocol::OWN_CORE_STATE_PREFIX`, kept equal by a runner test).
const OWN_CORE: CoreSpec = CoreSpec {
    license: "GPL-3.0-or-later",
    source: CoreSource::Bundled,
    experimental: true,
    state_stem_prefix: "nostyra-",
    ..CORE_DEFAULTS
};

/// SNES.
pub const NOSTYRA_SNES: CoreSpec = CoreSpec {
    id: "nostyra_snes",
    library_stem: "nostyra_snes_libretro",
    display_name: "Nostyra SNES",
    systems: &["snes"],
    ..OWN_CORE
};

/// NES.
pub const NOSTYRA_NES: CoreSpec = CoreSpec {
    id: "nostyra_nes",
    library_stem: "nostyra_nes_libretro",
    display_name: "Nostyra NES",
    systems: &["nes"],
    ..OWN_CORE
};

/// Game Boy and Game Boy Color.
pub const NOSTYRA_GB: CoreSpec = CoreSpec {
    id: "nostyra_gb",
    library_stem: "nostyra_gb_libretro",
    display_name: "Nostyra GB",
    systems: &["gb", "gbc"],
    ..OWN_CORE
};

/// Game Boy Advance.
pub const NOSTYRA_GBA: CoreSpec = CoreSpec {
    id: "nostyra_gba",
    library_stem: "nostyra_gba_libretro",
    display_name: "Nostyra GBA",
    systems: &["gba"],
    ..OWN_CORE
};

/// Mega Drive / Genesis, Master System, Game Gear and SG-1000.
pub const NOSTYRA_SEGA: CoreSpec = CoreSpec {
    id: "nostyra_sega",
    library_stem: "nostyra_sega_libretro",
    display_name: "Nostyra Sega",
    systems: &["genesis", "sms", "gg", "sg1000"],
    ..OWN_CORE
};

/// Atari 2600 and 7800.
pub const NOSTYRA_ATARI: CoreSpec = CoreSpec {
    id: "nostyra_atari",
    library_stem: "nostyra_atari_libretro",
    display_name: "Nostyra Atari",
    systems: &["atari2600", "atari7800"],
    ..OWN_CORE
};

/// Atari Lynx.
pub const NOSTYRA_LYNX: CoreSpec = CoreSpec {
    id: "nostyra_lynx",
    library_stem: "nostyra_lynx_libretro",
    display_name: "Nostyra Lynx",
    systems: &["lynx"],
    ..OWN_CORE
};

#[cfg(test)]
#[path = "own_core_specs_tests.rs"]
mod tests;
