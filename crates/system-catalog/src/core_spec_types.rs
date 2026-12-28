//! [`CoreSpec`] and its value types: BIOS files, core system assets (the small enums
//! are in `core_spec_enums.rs`); [`CORE_DEFAULTS`] for the fields most cores leave off.

pub use crate::core_spec_enums::{CoreSource, MemoryCardSlot, SaveRamMirror, SaveStateQuality};
use crate::netplay_spec_types::{MultitapSpec, NetplaySupport};
use crate::player_option_types::{LidSwitch, PlayerOption};
use crate::system_specs::AnalogSticks;

/// A BIOS file a core can use, identified by md5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareFile {
    /// Canonical lower-case file name (`scph1001.bin`).
    pub name: &'static str,
    pub md5: &'static str,
    /// Region it boots ("US", "JP", "EU").
    pub region: &'static str,
    /// Console model ("SCPH-1001").
    pub model: &'static str,
    /// Exact file size in bytes.
    pub size: u64,
    /// Folder under `<data>/system/` the core looks in (`""` = the system folder
    /// itself, `"dc"` for Flycast).
    pub subdir: &'static str,
}

/// How a core's BIOS folder is read and validated (Settings → BIOS, import, runner).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirmwareRule {
    /// The `firmware` list decides: files of a listed size, known names (md5 for a
    /// BIOS-switch core) or the PlayStation signature; the core has an HLE fallback.
    KnownFiles,
    /// Any 4–8 MiB file whose ROMDIR table has a `ROMVER` entry (PCSX2's own check;
    /// no md5 table, no HLE fallback). `subdir`: folder under `<data>/system/` the
    /// core scans; `option`: the core option the runner answers with the chosen
    /// file name (`pcsx2_bios`), both cores honour it.
    Ps2Romdir {
        subdir: &'static str,
        option: &'static str,
    },
}

/// A core option that picks the real BIOS or the core's HLE BIOS. Cores that boot a
/// present BIOS file without checking it (Flycast) get it answered by the runner: the
/// real BIOS only when a known file (name, size, md5) is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BiosOptionSwitch {
    pub key: &'static str,
    /// Value that lets the core boot the real BIOS file.
    pub real: &'static str,
    /// Value that forces the built-in HLE BIOS.
    pub hle: &'static str,
}

/// Files a core needs in `<data>/system/<dir>/` (fonts, dialogs, compat tables), shipped
/// by the libretro buildbot as a separate archive. Downloaded with the core into
/// `<cores>/<dir>/` and installed into the system folder by the runner before load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreAssets {
    /// Folder name under the system folder and beside the core library (`PPSSPP`).
    pub dir: &'static str,
    /// Files that must exist for the assets to count as installed; the first one is
    /// also compared by content to pick up a newer copy beside the core.
    pub markers: &'static [&'static str],
    /// Archive path under the buildbot root (`assets/system/PPSSPP.zip`).
    pub archive_path: &'static str,
}

/// Save-state size cap of most cores (largest state the runner reads or writes).
pub const DEFAULT_MAX_STATE_BYTES: u64 = 64 * 1024 * 1024;

/// One libretro core, downloaded or shipped with the app (see [`CoreSource`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreSpec {
    /// Nostyra core id (`cores.id`); equals `core_layer_id(library_name)` of the
    /// core, so `config/core/<id>.toml` is its config layer.
    pub id: &'static str,
    /// Library file name without the OS extension (`snes9x_libretro`).
    pub library_stem: &'static str,
    /// Display name for Settings → Cores and install prompts.
    pub display_name: &'static str,
    /// System ids this core plays.
    pub systems: &'static [&'static str],
    pub license: &'static str,
    /// Core options the host always answers (`GET_VARIABLE`), as `(key, value)`;
    /// every other key gets the core's default.
    pub fixed_options: &'static [(&'static str, &'static str)],
    /// Optional BIOS files the core looks for in `<data>/system/` (never bundled).
    pub firmware: &'static [FirmwareFile],
    /// How the BIOS folder is validated (see [`FirmwareRule`]); `KnownFiles` reads
    /// `firmware`, `Ps2Romdir` needs no list.
    pub firmware_rule: FirmwareRule,
    /// Option the runner answers with real/HLE BIOS from `firmware` (see
    /// [`BiosOptionSwitch`]); `None` when the core checks its BIOS itself.
    pub bios_switch: Option<BiosOptionSwitch>,
    /// Memory cards the core keeps per game (empty for cartridge cores).
    pub memory_cards: &'static [MemoryCardSlot],
    /// How exact the core's save states are (the libretro `.info` `savestate` field).
    pub savestates: SaveStateQuality,
    /// `RETRO_DEVICE_*` per port, set with `retro_set_controller_port_device` after
    /// load. Empty: never called (the core keeps its own default devices).
    pub port_devices: &'static [u32],
    /// Refuse save states whose length differs from the core's state size before
    /// they reach the core (Mupen64Plus-Next hangs on them).
    pub exact_state_size: bool,
    /// Never cache the state size: the core's `retro_serialize_size` changes without
    /// the `CORE_VARIABLE_SIZE` quirk (PPSSPP: 128 MiB before boot, then measured).
    /// The runner also holds a startup resume until the core has booted.
    pub requery_state_size: bool,
    /// Largest save state the runner writes or loads for this core.
    pub max_state_bytes: u64,
    /// System files the core needs beside its BIOS (`None`: nothing to install).
    pub system_assets: Option<CoreAssets>,
    /// Environment variables the runner sets in its own process before loading the
    /// core (PPSSPP: `CI`, so a release assert never opens a modal dialog).
    pub process_env: &'static [(&'static str, &'static str)],
    /// A loaded core without a hardware render context is fatal (exit 6): the core
    /// would silently fall back to a black Null renderer (Dolphin). Enforced by the
    /// runner from M14 phase 03.
    pub hw_render_required: bool,
    /// Refuse save states made by another core version instead of warning (the core
    /// accepts any blob; Dolphin). Enforced by the runner from M14 phase 03.
    pub strict_state_version: bool,
    /// Never unload the core library at session end: Dolphin hangs the session
    /// thread's exit after a `retro_unserialize` + unload (M14 spike). Enforced by
    /// the runner from M14 phase 03.
    pub keep_library_loaded: bool,
    /// Options RetroAchievements hardcore requires at exactly these values, on top of
    /// rcheevos' own disallowed-option table (which matches `library_name`; melonDS DS
    /// reports "melonDS DS", not rcheevos' "melonDS", so its DSi rule is restated here).
    pub hardcore_required_options: &'static [(&'static str, &'static str)],
    /// Always hand the core its content as a staged file `content.<ext>` (the runner
    /// preloads the cartridge, patched or not): Handy ignores the data pointer, re-reads
    /// the path and names its EEPROM file after it (`content.eeprom`, stable across a
    /// ROM rename, ZIP or soft patch).
    pub stage_content: bool,
    /// Online play (M20): offered or not (spike 00 synctest per core).
    pub netplay: NetplaySupport,
    /// Netplay room size and multitap setup per system (no entry: 2 players, no
    /// change to devices or options); applied only to rooms of more than 2 players.
    pub multitap: &'static [MultitapSpec],
    /// Where the library comes from: the buildbot, or built with the app.
    pub source: CoreSource,
    /// Still being tested: labelled in Settings, and Play names the standard core to turn to.
    pub experimental: bool,
    /// Prefix of the core's save-state file names. States are core-specific, so a
    /// core that can replace another on the same system keeps its own (`nostyra-` →
    /// `nostyra-slot3.state`); empty for the standard cores (`slot3.state`).
    pub state_stem_prefix: &'static str,
    /// File in the game's save folder for `RETRO_MEMORY_SAVE_RAM` instead of
    /// `save.srm`: the name another core of the system writes by itself.
    pub save_ram_file: Option<&'static str>,
    /// A second file in the save folder that the core reads and writes by itself and also
    /// shows as memory (`libretro_host::RETRO_MEMORY_SAVE_FILE`): resume points are
    /// compared with it, too. Other cores answer that memory id with something else.
    pub visible_save_file: Option<&'static str>,
    /// `(system, file)`: the one of the core's systems where that file is another. Ask
    /// [`CoreSpec::visible_save_file_on`].
    pub other_visible_save_file: Option<(&'static str, &'static str)>,
    /// Memory cards that the core reads and writes by itself in files that it names after the
    /// game (`<product>.A1.bin`): how those names end. The core tells the host names and
    /// contents (`CoreSession::own_save_files`), and resume points are compared with all of
    /// them. Only for cores whose save states hold the cards.
    pub card_file_endings: &'static [&'static str],
    /// How much battery RAM the core reports until the game has written, if only that tells
    /// which chip its card has: what is empty (0xFF) behind the save file is no part of it
    /// then. The core must start with such an empty memory.
    pub unsettled_save_ram: Option<usize>,
    /// Second copy of the battery RAM for a core that reads another file than
    /// `save.srm` (which phones and the web edition share).
    pub save_ram_mirror: Option<SaveRamMirror>,
    /// File for `RETRO_MEMORY_RTC` instead of `rtc.bin`: the core keeps its clock in
    /// a format the system's other cores cannot read.
    pub rtc_file: Option<&'static str>,
    /// Sticks this core reads, when that is not what the system says
    /// (`SystemSpec::analog_sticks`, see [`analog_sticks_for`](crate::analog_sticks_for)).
    /// Desktop only: phones and the web edition have rules of their own.
    pub analog_sticks: Option<AnalogSticks>,
    /// Pad actions this core knows beyond those of its systems (`SystemSpec::pad_actions`,
    /// which the web edition reads, too). See [`pad_actions_for`](crate::pad_actions_for).
    pub extra_pad_actions: &'static [&'static str],
    /// The core gets the controller's motors (`GET_RUMBLE_INTERFACE`).
    pub rumble: bool,
    /// MiB of history that rewind keeps on the desktop unless the player chooses another
    /// number (`rewind.buffer_mb`), for states that change much from one to the next.
    pub rewind_buffer_mb: Option<u32>,
    /// Options the pause menu offers for this core.
    pub player_options: &'static [PlayerOption],
    /// The console can be folded (pause menu, `toggle_lid` hotkey).
    pub lid: Option<LidSwitch>,
}

impl CoreSpec {
    /// Our own cores copy what they need of the game file while they load it, so the host
    /// need not hold it as well (`nostyra-core-kit`: a machine cannot keep the borrowed file).
    pub fn copies_game_file(&self) -> bool {
        self.source == CoreSource::Bundled
    }

    /// `visible_save_file` for games of `system_id`.
    pub fn visible_save_file_on(&self, system_id: &str) -> Option<&'static str> {
        match self.other_visible_save_file {
            Some((system, file)) if system == system_id => Some(file),
            _ => self.visible_save_file,
        }
    }

    /// `player_options` for games of `system_id`.
    pub fn player_options_on(&self, system_id: &str) -> Vec<&'static PlayerOption> {
        let options = self.player_options.iter();
        options
            .filter(|option| option.only_on.is_none_or(|system| system == system_id))
            .collect()
    }
}

/// Defaults for the fields most cores do not use; registry entries end with
/// `..CORE_DEFAULTS` after their own fields.
pub const CORE_DEFAULTS: CoreSpec = CoreSpec {
    id: "",
    library_stem: "",
    display_name: "",
    systems: &[],
    license: "",
    fixed_options: &[],
    firmware: &[],
    firmware_rule: FirmwareRule::KnownFiles,
    bios_switch: None,
    memory_cards: &[],
    savestates: SaveStateQuality::Deterministic,
    port_devices: &[],
    exact_state_size: false,
    requery_state_size: false,
    max_state_bytes: DEFAULT_MAX_STATE_BYTES,
    system_assets: None,
    process_env: &[],
    hw_render_required: false,
    strict_state_version: false,
    keep_library_loaded: false,
    hardcore_required_options: &[],
    stage_content: false,
    netplay: NetplaySupport::No,
    multitap: &[],
    source: CoreSource::Buildbot,
    experimental: false,
    state_stem_prefix: "",
    save_ram_file: None,
    visible_save_file: None,
    other_visible_save_file: None,
    card_file_endings: &[],
    unsettled_save_ram: None,
    save_ram_mirror: None,
    rtc_file: None,
    analog_sticks: None,
    extra_pad_actions: &[],
    rumble: false,
    rewind_buffer_mb: None,
    player_options: &[],
    lid: None,
};
