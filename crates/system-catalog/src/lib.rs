//! Single owner of "which systems and cores exist": file rules, size limits, DAT
//! and thumbnail names, pad actions and the core that plays each system. Read by
//! game-library (scan), the runner (size limits, saves folder), the launcher (core
//! per game, UI labels), artwork-cache and core-manager — none hard-codes a system.
//!
//! How to add a system: add a [`SystemSpec`] to `system_specs.rs` (or the family
//! file: `handheld_system_specs.rs`, `nintendo_64_system_spec.rs`,
//! `sega_system_specs.rs`, `dreamcast_system_spec.rs`, `ps2_system_spec.rs`,
//! `psp_system_spec.rs`, `nds_system_spec.rs`, `gamecube_wii_system_specs.rs`,
//! `atari_system_specs.rs`,
//! disc systems `disc_system_specs.rs`) and to [`ALL_SYSTEMS`], add or extend a
//! [`CoreSpec`] in `core_specs.rs` (or its family file, e.g. `atari_core_specs.rs`;
//! `own_core_specs.rs` for a core we write ourselves;
//! one core per system or one for several), vendor its DAT + metadat files and add its `platforms` row in a
//! storage-db migration.
//!
//! Files are classified by content (extension → candidates → size → probe), never
//! by folder name (see [`classify`]).

#![deny(unsafe_code)]

mod atari_core_specs;
mod atari_system_specs;
mod classify_error;
mod content_probe_checks;
mod core_fixed_options;
mod core_lookups;
mod core_spec_enums;
mod core_spec_types;
mod core_specs;
mod disc_probe;
mod disc_system_specs;
mod dreamcast_core_spec;
mod dreamcast_system_spec;
mod firmware_lists;
mod firmware_scan_rule;
mod firmware_status;
mod foreign_executable_probe;
mod gamecube_wii_core_spec;
mod gamecube_wii_system_specs;
mod graphics_quality;
mod handheld_system_specs;
mod mega_drive_smd_layout;
mod n64_byte_order;
mod nds_core_spec;
mod nds_header_probe;
mod nds_system_spec;
mod netplay_core_multitap;
mod netplay_core_rules;
mod netplay_spec_types;
mod nintendo_64_system_spec;
mod own_core_specs;
mod per_extension_probe;
mod player_option_types;
pub mod ps2_bios_pick;
mod ps2_bios_romdir;
/// Synthetic PS2 BIOS images for tests here and in dependent crates (feature
/// `test-fixtures`, dev-dependencies only; never real BIOS bytes).
#[cfg(any(test, feature = "test-fixtures"))]
pub mod ps2_bios_test_image;
mod ps2_core_specs;
mod ps2_system_spec;
mod ps2_video_mode;
mod psp_core_spec;
mod psp_system_spec;
mod rom_classifier;
mod rom_header_rules;
mod sega_system_specs;
mod snes_nes_system_specs;
mod system_groups;
mod system_specs;
mod touch_screen_rule;
mod web_core_specs;

#[cfg(test)]
mod atari_core_spec_tests;
#[cfg(test)]
mod atari_system_spec_tests;
#[cfg(test)]
mod ra_console_id_tests;

pub use atari_core_specs::{HANDY, PROSYSTEM, STELLA};
pub use atari_system_specs::{ATARI2600, ATARI7800, LYNX};
pub use core_lookups::{
    analog_sticks_for, core, core_for_library, cores_for_system, default_core_for_system,
    pad_actions_for, pad_actions_of_every_core, standard_core_for_system, systems_for_core,
};
pub use core_specs::{
    BiosOptionSwitch, CoreAssets, CoreSource, CoreSpec, FirmwareFile, FirmwareRule, MemoryCardSlot,
    SaveRamMirror, SaveStateQuality, CORES, CORE_DEFAULTS, DEFAULT_MAX_STATE_BYTES,
    GENESIS_PLUS_GX, MESEN, MGBA, MUPEN64PLUS_NEXT, PCSX_REARMED, SNES9X,
};
pub use disc_probe::{DiscProbe, DiscSignature, Media, NoDiscProbe};
pub use disc_system_specs::PSX;
pub use dreamcast_core_spec::FLYCAST;
pub use dreamcast_system_spec::DREAMCAST;
pub use firmware_status::{
    bios_regions, firmware_dir, is_valid_bios, scan_firmware, BiosChoice, BiosFileStatus,
    FirmwareReport, ANY_REGION, BIOS_BYTES, BIOS_HEAD_BYTES, BIOS_REGIONS,
};
pub use gamecube_wii_core_spec::DOLPHIN;
pub use gamecube_wii_system_specs::{GC, WII};
pub use graphics_quality::{graphics_option, GRAPHICS_LOW, GRAPHICS_SETTING};
pub use handheld_system_specs::{GB, GBA, GBC};
#[doc(hidden)]
pub use mega_drive_smd_layout::raw_to_smd;
pub use mega_drive_smd_layout::rom_image_for_hash;
#[doc(hidden)]
pub use n64_byte_order::n64_to_order;
pub use n64_byte_order::{normalise_in_place, N64ByteOrder};
pub use nds_core_spec::MELONDS_DS;
pub use nds_header_probe::{crc16_modbus, NDS_DSI_ONLY};
pub use nds_system_spec::NDS;
pub use netplay_core_rules::{
    multitap_for, multitap_options_for, netplay_eligibility, netplay_max_players, port_devices_for,
    NetplayQuirks, NetplayRefusal,
};
pub use netplay_spec_types::{
    MultitapSpec, NetplaySupport, DEFAULT_NETPLAY_PLAYERS, DEVICE_GPGX_MASTER_TAP,
    DEVICE_GPGX_TEAM_PLAYER_3B, DEVICE_JOYPAD, DEVICE_JOYPAD_MULTITAP, SINGLE_PLAYER,
};
pub use nintendo_64_system_spec::NINTENDO_64;
pub use own_core_specs::{
    NOSTYRA_ATARI, NOSTYRA_DREAMCAST, NOSTYRA_GAMECUBE, NOSTYRA_GB, NOSTYRA_GBA, NOSTYRA_LYNX,
    NOSTYRA_N64, NOSTYRA_NDS, NOSTYRA_NES, NOSTYRA_PS2, NOSTYRA_PSP, NOSTYRA_PSX, NOSTYRA_SEGA,
    NOSTYRA_SNES, WII_CONTROLS_OPTION,
};
pub use per_extension_probe::{dat_identified_candidates, ExtCheck, ExtensionCheck};
pub use player_option_types::{LidSwitch, PlayerOption};
pub use ps2_bios_romdir::{parse_ps2_bios, Ps2BiosVersion, PS2_BIOS_MAX_BYTES, PS2_BIOS_MIN_BYTES};
pub use ps2_core_specs::{PCEE2, PS2_BIOS_RULE, PS2_MEMCARD_SUBDIR};
pub use ps2_system_spec::PS2;
pub use ps2_video_mode::Ps2VideoMode;
pub use psp_core_spec::PPSSPP;
pub use psp_system_spec::PSP;
pub use rom_classifier::{
    candidates_for_extension, classify, classify_among, classify_path, classify_with_head,
    read_probe_bytes, ClassifyError,
};
pub use rom_header_rules::{
    hash_skip_len, ines_header_len, ines_mapper, magic_header_len, ContentProbe, HeaderRule,
    PROBE_BYTES,
};
pub use sega_system_specs::{GENESIS, GG, SG1000, SMS};
pub use system_groups::{
    android_core, android_core_id, android_cores_for_system, has_large_states, ios_core,
    ios_core_id, ios_cores_for_system, mobile_analog_pad_device, mobile_analog_pad_needs_chord,
    mobile_core_options, mobile_core_rewinds, mobile_core_shares_states, mobile_rewinds,
    mobile_sticks_always_on, own_core_for_system, plays_from_zip_archive, plays_on_android,
    plays_on_ios, ANDROID_OWN_CORES, ANDROID_SYSTEMS, IOS_OWN_CORES, IOS_SYSTEMS,
    LARGE_STATE_SYSTEMS, ZIP_ARCHIVE_SYSTEMS,
};
pub use system_specs::{system, AnalogSticks, SystemSpec, ALL_SYSTEMS, DISPLAY_ORDER, NES, SNES};
pub use touch_screen_rule::{touch_rect, TouchRect, TouchScreenRule};
pub use web_core_specs::{
    web_shared_core, WebCore, WEB_CORES, WEB_FCEUMM, WEB_GENESIS_PLUS_GX, WEB_HANDY, WEB_MGBA,
    WEB_ONLY_CORES, WEB_PCSX_REARMED, WEB_PROSYSTEM, WEB_SNES9X, WEB_STELLA2014,
};
