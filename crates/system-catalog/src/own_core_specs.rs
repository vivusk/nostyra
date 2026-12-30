//! The cores we write ourselves (`crates/nostyra-*`): built and shipped with the app,
//! playing their systems by default, with the standard core to choose instead. Adding one is one
//! [`CoreSpec`] here plus its place in `CORES` and its line in `scripts/own-cores.txt`.

use crate::core_spec_types::{
    CoreSource, CoreSpec, MemoryCardSlot, SaveRamMirror, SaveStateQuality, CORE_DEFAULTS,
};
use crate::graphics_quality::{GRAPHICS_SETTING, RESOLUTION_OPTION};
use crate::netplay_core_multitap::{
    FOUR_PORTS, GENESIS_PLUS_GX_MULTITAP, MESEN_MULTITAP, NOSTYRA_PSX_MULTITAP, SNES9X_MULTITAP,
};
use crate::netplay_spec_types::{NetplaySupport, SINGLE_PLAYER};
use crate::player_option_types::{LidSwitch, PlayerOption};
use crate::system_specs::AnalogSticks;

/// What all our own cores share. Their states keep names of their own beside the
/// standard core's (`ipc_protocol::OWN_CORE_STATE_PREFIX`, kept equal by a runner test).
/// Online play: every core passed the runner's `own_cores_netplay_synctest` on all its
/// systems, with the multitaps below, but no player has used them online yet. A new core
/// that has not passed says `netplay: NetplaySupport::No`.
const OWN_CORE: CoreSpec = CoreSpec {
    license: "GPL-3.0-or-later",
    source: CoreSource::Bundled,
    experimental: true,
    state_stem_prefix: "nostyra-",
    netplay: NetplaySupport::Experimental,
    ..CORE_DEFAULTS
};

/// The option of the cores that can draw beside the emulation, on another processor.
const fn drawing_thread(key: &'static str, live: bool) -> PlayerOption {
    PlayerOption {
        key,
        label: "Drawing thread",
        values: &[("enabled", "On"), ("disabled", "Off")],
        live,
        only_on: None,
        setting: None,
    }
}

/// The option of the cores that can share a picture between several processors.
const fn drawing_threads(key: &'static str) -> PlayerOption {
    PlayerOption {
        key,
        label: "Drawing threads",
        values: &[
            ("auto", "Automatic"),
            ("1", "1"),
            ("2", "2"),
            ("3", "3"),
            ("4", "4"),
            ("6", "6"),
        ],
        live: false,
        only_on: None,
        setting: None,
    }
}

/// SNES. The cartridge clock has a file of its own (also in
/// `ipc_protocol::OWN_CLOCK_FILE_NAME`): Snes9x's 20 bytes carry the time its game was
/// loaded, not the time the digits belong to, and it goes on from the digits as if the
/// game had never been closed, so neither core could trust the other's clock.
pub const NOSTYRA_SNES: CoreSpec = CoreSpec {
    id: "nostyra_snes",
    library_stem: "nostyra_snes_libretro",
    display_name: "Nostyra SNES",
    systems: &["snes"],
    multitap: SNES9X_MULTITAP,
    rtc_file: Some("rtc.nostyra.bin"),
    ..OWN_CORE
};

/// NES. Mesen keeps the EEPROM of a few Bandai games in `<content>.eeprom256` /
/// `.eeprom128`, not in its battery RAM.
pub const NOSTYRA_NES: CoreSpec = CoreSpec {
    id: "nostyra_nes",
    library_stem: "nostyra_nes_libretro",
    display_name: "Nostyra NES",
    systems: &["nes"],
    multitap: MESEN_MULTITAP,
    save_ram_mirror: Some(SaveRamMirror::SizedSuffix {
        sizes: &[256, 128],
        prefix: "eeprom",
        mappers: &[16, 159],
    }),
    ..OWN_CORE
};

/// Game Boy and Game Boy Color.
pub const NOSTYRA_GB: CoreSpec = CoreSpec {
    id: "nostyra_gb",
    library_stem: "nostyra_gb_libretro",
    display_name: "Nostyra GB",
    systems: &["gb", "gbc"],
    multitap: &[SINGLE_PLAYER],
    ..OWN_CORE
};

/// Game Boy Advance.
pub const NOSTYRA_GBA: CoreSpec = CoreSpec {
    id: "nostyra_gba",
    library_stem: "nostyra_gba_libretro",
    display_name: "Nostyra GBA",
    systems: &["gba"],
    multitap: &[SINGLE_PLAYER],
    ..OWN_CORE
};

/// Mega Drive / Genesis, Master System, Game Gear and SG-1000.
pub const NOSTYRA_SEGA: CoreSpec = CoreSpec {
    id: "nostyra_sega",
    library_stem: "nostyra_sega_libretro",
    display_name: "Nostyra Sega",
    systems: &["genesis", "sms", "gg", "sg1000"],
    multitap: GENESIS_PLUS_GX_MULTITAP,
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

/// Atari Lynx. Shares the EEPROM file that Handy writes by itself (`content` is the
/// staged content's name).
pub const NOSTYRA_LYNX: CoreSpec = CoreSpec {
    id: "nostyra_lynx",
    library_stem: "nostyra_lynx_libretro",
    display_name: "Nostyra Lynx",
    systems: &["lynx"],
    multitap: &[SINGLE_PLAYER],
    save_ram_file: Some("content.eeprom"),
    ..OWN_CORE
};

/// Memory cards of both PlayStation cores: the second one is a file that they read and write
/// by themselves (`ipc_protocol::SECOND_CARD_FILE_NAME`, kept equal by a runner test).
pub(crate) const PLAYSTATION_CARDS: &[MemoryCardSlot] = &[
    MemoryCardSlot::SaveRam,
    MemoryCardSlot::CoreFile(SECOND_CARD_FILE),
];
const SECOND_CARD_FILE: &str = "pcsx-card2.mcd";

/// PlayStation. Has a BIOS of its own, so no file is asked for. Unlike PCSX ReARMed it reads
/// the sticks on the desktop, too: while a game has not turned them on, the left one is the
/// cross.
pub const NOSTYRA_PSX: CoreSpec = CoreSpec {
    id: "nostyra_psx",
    library_stem: "nostyra_psx_libretro",
    display_name: "Nostyra PS1",
    systems: &["psx"],
    memory_cards: PLAYSTATION_CARDS,
    visible_save_file: Some(SECOND_CARD_FILE),
    multitap: NOSTYRA_PSX_MULTITAP,
    analog_sticks: Some(AnalogSticks::Both),
    extra_pad_actions: &[
        "l3",
        "r3",
        "lstick_up",
        "lstick_down",
        "lstick_left",
        "lstick_right",
        "rstick_up",
        "rstick_down",
        "rstick_left",
        "rstick_right",
    ],
    rumble: true,
    ..OWN_CORE
};

/// Nintendo DS. Needs no BIOS or firmware files. The right stick moves a cursor over the lower
/// screen and R2 presses it, as with melonDS DS (`SystemSpec::pad_actions`).
/// Not online: what the pen does is not sent to the other player, and the clock on the card
/// follows each computer's own.
pub const NOSTYRA_NDS: CoreSpec = CoreSpec {
    id: "nostyra_nds",
    library_stem: "nostyra_nds_libretro",
    display_name: "Nostyra DS",
    systems: &["nds"],
    netplay: NetplaySupport::No,
    multitap: &[SINGLE_PLAYER],
    unsettled_save_ram: Some(1 << 20),
    player_options: &[drawing_thread("nostyra_nds_drawing_thread", true)],
    lid: Some(LidSwitch {
        key: "nostyra_nds_lid",
        open: "open",
        closed: "closed",
    }),
    ..OWN_CORE
};

/// Nintendo 64. Draws without a graphics card, unlike Mupen64Plus-Next, and its states are
/// exact: so it can be played online.
pub const NOSTYRA_N64: CoreSpec = CoreSpec {
    id: "nostyra_n64",
    library_stem: "nostyra_n64_libretro",
    display_name: "Nostyra N64",
    systems: &["n64"],
    multitap: FOUR_PORTS,
    rumble: true,
    // 64 MiB hold six seconds of Conker's Bad Fur Day.
    rewind_buffer_mb: Some(256),
    player_options: &[
        PlayerOption {
            key: "nostyra_n64_pak1",
            label: "Controller 1",
            values: &[
                ("automatic", "Automatic"),
                ("controller pak", "Memory card"),
                ("rumble pak", "Rumble"),
            ],
            live: false,
            only_on: None,
            setting: None,
        },
        drawing_thread("nostyra_n64_drawing_thread", false),
    ],
    ..OWN_CORE
};

/// Dreamcast. Draws without a graphics card and needs no BIOS files. Its memory cards are
/// Flycast's (`ipc_protocol::CARD_FILE_ENDINGS`, kept equal by a runner test), but its states
/// hold them, so loading one takes them back.
/// Not online: nobody has tried whether two of them stay together.
pub const NOSTYRA_DREAMCAST: CoreSpec = CoreSpec {
    id: "nostyra_dreamcast",
    library_stem: "nostyra_dreamcast_libretro",
    display_name: "Nostyra Dreamcast",
    systems: &["dreamcast"],
    // 29 MB. On an Apple M4 Pro, taking one takes 4 to 8 ms, one frame of run-ahead brings Dead
    // or Alive 2 from 4 ms per picture to 21, and 64 MiB hold less than two seconds of rewind.
    savestates: SaveStateQuality::TooLarge,
    netplay: NetplaySupport::No,
    card_file_endings: &[".A1.bin", ".B1.bin", ".C1.bin", ".D1.bin"],
    rumble: true,
    player_options: &[drawing_threads("nostyra_dreamcast_threads")],
    ..OWN_CORE
};

/// PSP. Draws without a graphics card and needs no system files. The memory stick is the
/// game's save folder, as with PPSSPP, and the core writes its files there itself. No state
/// holds them, so loading one takes no save back. PPSSPP loads the saves of this core, but
/// encrypts its own: this core says that it cannot read those, and never writes over them.
/// Not online: rollback finds no difference (`own_cores_netplay_synctest_psp`), but takes and
/// loads such large states all the time.
pub const NOSTYRA_PSP: CoreSpec = CoreSpec {
    id: "nostyra_psp",
    library_stem: "nostyra_psp_libretro",
    display_name: "Nostyra PSP",
    systems: &["psp"],
    // 37 MB, handled like the Dreamcast's. In a quiet scene of Crisis Core on an Apple M4 Pro,
    // taking one takes 0.9 ms, one frame of run-ahead brings a picture from 0.2 ms to 2.4, and
    // 64 MiB hold 6 to 11 seconds of rewind. Slower computers have no such room.
    savestates: SaveStateQuality::TooLarge,
    netplay: NetplaySupport::No,
    player_options: &[drawing_threads("nostyra_psp_threads")],
    ..OWN_CORE
};

/// Memory card in slot A of our GameCube core (`ipc_protocol::OWN_GAMECUBE_CARD_FILE_NAME`,
/// kept equal by a runner test).
const GAMECUBE_CARD_FILE: &str = "gamecube-card-a.raw";

/// What a Wii game keeps (`ipc_protocol::OWN_WII_SAVES_FILE_NAME`, kept equal by a runner test).
const WII_SAVES_FILE: &str = "wii-saves.bin";

/// GameCube. It draws with the graphics card (in browsers: WebGPU) and translates code, except on
/// iOS, which forbids that: there it needs a fast device. No system files. The memory card
/// is one file, where Dolphin has a file for every save: a new card begins with Dolphin's saves,
/// but nothing goes the other way. States hold the card, as on PS1.
///
/// Wii: only discs that are decrypted already. Its saves are one file too, handled like the card.
///
/// Library kept loaded: on Windows (Direct3D 12 and Vulkan) the process crashes with 0xC0000005
/// when a library that has opened the graphics card is unloaded. The runner hard-exits instead.
pub const NOSTYRA_GAMECUBE: CoreSpec = CoreSpec {
    id: "nostyra_gamecube",
    library_stem: "nostyra_gamecube_libretro",
    display_name: "Nostyra GameCube",
    systems: &["gc", "wii"],
    // 47 MB at every resolution, 97 to 107 MB on the Wii; games with more pictures have more. On
    // an Apple M4 Pro, taking one takes 10 to 48 ms, most of it for the pictures that only the
    // graphics card has.
    savestates: SaveStateQuality::TooLarge,
    max_state_bytes: 256 * 1024 * 1024,
    keep_library_loaded: true,
    netplay: NetplaySupport::No,
    visible_save_file: Some(GAMECUBE_CARD_FILE),
    other_visible_save_file: Some((WII, WII_SAVES_FILE)),
    rumble: true,
    player_options: &[
        PlayerOption {
            key: RESOLUTION_OPTION,
            label: "Resolution",
            values: &[
                ("1x", "1× (console)"),
                ("2x", "2×"),
                ("3x", "3×"),
                ("4x", "4×"),
            ],
            live: false,
            only_on: None,
            setting: None,
        },
        PlayerOption {
            key: WII_CONTROLS_OPTION,
            label: "Controls",
            values: &[
                ("Wii Remote and Nunchuk", "Remote + Nunchuk"),
                ("Wii Remote", "Remote"),
                ("Wii Remote sideways", "Remote sideways"),
                ("GameCube controller", "GameCube pad"),
            ],
            live: true,
            only_on: Some(WII),
            setting: None,
        },
        PlayerOption {
            key: "nostyra_gamecube_wii_picture",
            label: "Picture",
            values: &[("16:9", "16:9"), ("4:3", "4:3")],
            live: false,
            only_on: Some(WII),
            setting: None,
        },
    ],
    ..OWN_CORE
};
const WII: &str = "wii";
/// How the player holds a Wii Remote. Phones and browsers offer it on the game screen.
pub const WII_CONTROLS_OPTION: &str = "nostyra_gamecube_wii_controls";

/// Memory card in slot 1 of our PS2 core (`ipc_protocol::OWN_PS2_CARD_FILE_NAME`, kept equal by a
/// runner test).
const PS2_CARD_FILE: &str = "ps2-card-1.ps2";

/// PlayStation 2. Draws and translates like the GameCube core. No BIOS file, no OpenGL. Every
/// game has a memory card of its own, where PCEE2 has one for all; the files have the same
/// format. States hold the card, as on PS1. Library kept loaded, as for the GameCube core.
pub const NOSTYRA_PS2: CoreSpec = CoreSpec {
    id: "nostyra_ps2",
    library_stem: "nostyra_ps2_libretro",
    display_name: "Nostyra PS2",
    systems: &["ps2"],
    // 51 MB.
    savestates: SaveStateQuality::TooLarge,
    max_state_bytes: 128 * 1024 * 1024,
    keep_library_loaded: true,
    netplay: NetplaySupport::No,
    visible_save_file: Some(PS2_CARD_FILE),
    rumble: true,
    player_options: &[PlayerOption {
        key: "nostyra_ps2_graphics",
        label: "Graphics",
        values: &[("normal", "Normal"), ("low", "Low")],
        live: true,
        only_on: Some("ps2"),
        setting: Some(GRAPHICS_SETTING),
    }],
    ..OWN_CORE
};

#[cfg(test)]
#[path = "own_core_specs_tests.rs"]
mod tests;
