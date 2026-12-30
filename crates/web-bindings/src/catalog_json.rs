//! The system registry as the web launcher needs it: the desktop `SystemView` fields
//! (same camelCase names as `get_systems`) plus what only the web uses — media, the
//! EmulatorJS core and its save folder, the shared core config layer, BIOS files.

use serde::Serialize;
use system_catalog::{
    default_core_for_system, netplay_eligibility, netplay_max_players, own_core_for_system,
    standard_core_for_system, web_shared_core, Media, NetplaySupport, SystemSpec, ALL_SYSTEMS,
    DISPLAY_ORDER,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSystemView {
    pub id: &'static str,
    pub display_name: &'static str,
    pub short_label: &'static str,
    pub extensions: &'static [&'static str],
    pub pad_actions: &'static [&'static str],
    pub pad_labels: Vec<PadLabel>,
    pub core_id: &'static str,
    /// Display name of the desktop core (`"PCSX ReARMed"`; Settings → BIOS).
    pub core_name: &'static str,
    /// `"cartridge"` / `"disc"`.
    pub media: &'static str,
    /// EmulatorJS core; `None` = not playable in the browser.
    pub web_core: Option<WebCoreView>,
    /// Our own core for the system, played by the web edition's own player when the user
    /// chooses it.
    pub own_core: Option<OwnCoreView>,
    /// `"touch"`: part of the picture is a touch screen; `"aim"`: the player points at the
    /// picture; `None`: neither.
    pub pointer: Option<&'static str>,
    /// `config/core/<id>.toml` the web reads and writes too (same libretro core as
    /// the desktop); `None` = no core layer on the web (NES: FCEUmm ≠ Mesen).
    pub core_layer_id: Option<&'static str>,
    /// BIOS files of the desktop core (shown in Settings → BIOS, fed to EmulatorJS).
    pub firmware: Vec<FirmwareView>,
    /// Bundled No-Intro / Redump DAT and metadat file names (libretro-database).
    pub dat_file: &'static str,
    pub metadat_file: &'static str,
    /// libretro-thumbnails repository of the system's artwork.
    pub thumbnails_repo: &'static str,
    /// Position in the Library system filter (`DISPLAY_ORDER`).
    pub display_rank: usize,
    /// Play online support of the DESKTOP core (`"yes"` / `"experimental"` / `"no"`,
    /// the launcher's registry pre-check). The browser has no netplay: it shows
    /// Play online with a "desktop app only" notice for these systems.
    pub desktop_netplay: &'static str,
    /// Largest desktop netplay room of the system (players).
    pub desktop_netplay_players: u8,
}

#[derive(Debug, Serialize)]
pub struct PadLabel {
    pub action: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebCoreView {
    pub ejs_core: &'static str,
    pub save_dir: &'static str,
}

/// Same facts as the desktop's `CoreSpec`; file names lie in the game's save folder.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnCoreView {
    pub id: &'static str,
    pub display_name: &'static str,
    pub library_stem: &'static str,
    pub sram_file: &'static str,
    pub rtc_file: &'static str,
    /// The second save file of a core that has one.
    pub save_file: Option<&'static str>,
    /// The file that holds everything a game saves, in a size of its own each time
    /// (`CoreSpec::other_visible_save_file`). The core hands it over like files of programs.
    pub whole_save_file: Option<&'static str>,
    /// Its memory cards are files named after the game (`is_card_file_name`).
    pub has_card_files: bool,
    /// `CoreSpec::unsettled_save_ram`.
    pub unsettled_sram: Option<usize>,
    /// Pad actions beyond the system's (sticks).
    pub extra_pad_actions: &'static [&'static str],
    /// Options that the core has for this system alone, as the player finds them in the
    /// desktop's pause menu.
    pub options: Vec<OptionView>,
}

#[derive(Debug, Serialize)]
pub struct OptionView {
    pub key: &'static str,
    pub label: &'static str,
    /// `[value, label]`; the first is what the core does by itself.
    pub values: &'static [(&'static str, &'static str)],
    /// The core takes a new value while the game runs.
    pub live: bool,
    /// Dotted key of a config layer that keeps it.
    pub setting: String,
}

#[derive(Debug, Serialize)]
pub struct FirmwareView {
    pub name: &'static str,
    /// Console model ("SCPH-5501"), shown for a file stored under this name.
    pub model: &'static str,
    pub md5: &'static str,
    pub region: &'static str,
    pub size: u64,
    pub subdir: &'static str,
}

/// Every registry system, registry order.
pub fn web_systems() -> Vec<WebSystemView> {
    ALL_SYSTEMS.iter().map(|spec| view(spec)).collect()
}

fn view(spec: &'static SystemSpec) -> WebSystemView {
    WebSystemView {
        id: spec.id,
        display_name: spec.display_name,
        short_label: spec.short_label,
        extensions: spec.extensions,
        pad_actions: spec.pad_actions,
        pad_labels: spec
            .pad_labels
            .iter()
            .map(|&(action, label)| PadLabel { action, label })
            .collect(),
        core_id: spec.standard_core_id,
        core_name: standard_core_for_system(spec.id).map_or("", |core| core.display_name),
        media: match spec.media {
            Media::Cartridge => "cartridge",
            Media::Disc => "disc",
        },
        web_core: spec.web_core.map(|core| WebCoreView {
            ejs_core: core.ejs_core,
            save_dir: core.save_dir,
        }),
        own_core: own_core(spec.id),
        pointer: spec
            .touch_screen
            .map(|rule| if rule.aims() { "aim" } else { "touch" }),
        core_layer_id: web_shared_core(spec.id).map(|core| core.id),
        dat_file: spec.dat_file,
        metadat_file: spec.metadat_file,
        thumbnails_repo: spec.thumbnails_repo,
        display_rank: DISPLAY_ORDER
            .iter()
            .position(|shown| shown.id == spec.id)
            .unwrap_or(usize::MAX),
        desktop_netplay: desktop_netplay(spec.id),
        desktop_netplay_players: default_core_for_system(spec.id)
            .map_or(0, |core| netplay_max_players(core, spec.id)),
        firmware: standard_core_for_system(spec.id)
            .map(|core| core.firmware)
            .unwrap_or_default()
            .iter()
            .map(|f| FirmwareView {
                name: f.name,
                model: f.model,
                md5: f.md5,
                region: f.region,
                size: f.size,
                subdir: f.subdir,
            })
            .collect(),
    }
}

fn own_core(system_id: &str) -> Option<OwnCoreView> {
    let core = own_core_for_system(system_id)?;
    Some(OwnCoreView {
        id: core.id,
        display_name: core.display_name,
        library_stem: core.library_stem,
        sram_file: core.save_ram_file.unwrap_or(ipc_protocol::SRAM_FILE_NAME),
        rtc_file: core.rtc_file.unwrap_or(ipc_protocol::RTC_FILE_NAME),
        save_file: core
            .other_visible_save_file
            .is_none_or(|(system, _)| system != system_id)
            .then_some(core.visible_save_file)
            .flatten(),
        whole_save_file: core
            .other_visible_save_file
            .filter(|(system, _)| *system == system_id)
            .map(|(_, name)| name),
        has_card_files: !core.card_file_endings.is_empty(),
        unsettled_sram: core.unsettled_save_ram,
        extra_pad_actions: core.extra_pad_actions,
        options: core
            .player_options
            .iter()
            .filter(|option| option.only_on == Some(system_id))
            .map(|option| OptionView {
                key: option.key,
                label: option.label,
                values: option.values,
                live: option.live,
                setting: option.setting.map_or_else(
                    || config_layers::core_option_layer_key(option.key),
                    str::to_owned,
                ),
            })
            .collect(),
    })
}

/// The desktop launcher's registry-only netplay pre-check, as a JSON tag.
fn desktop_netplay(system_id: &str) -> &'static str {
    let support = default_core_for_system(system_id)
        .and_then(|core| netplay_eligibility(core, core.savestates, None).ok());
    match support {
        Some(NetplaySupport::Yes) => "yes",
        Some(NetplaySupport::Experimental) => "experimental",
        Some(NetplaySupport::No) | None => "no",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_fields_follow_the_registry() {
        let json = serde_json::to_value(web_systems()).unwrap();
        let psx = json
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "psx")
            .unwrap();
        assert_eq!(psx["media"], "disc");
        assert_eq!(psx["webCore"]["ejsCore"], "pcsx_rearmed");
        assert_eq!(psx["webCore"]["saveDir"], "PCSX-ReARMed");
        assert_eq!(psx["coreLayerId"], "pcsx-rearmed");
        assert!(!psx["firmware"].as_array().unwrap().is_empty());
        let nes = json
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "nes")
            .unwrap();
        assert_eq!(nes["webCore"]["ejsCore"], "fceumm");
        assert!(nes["coreLayerId"].is_null());
        assert!(nes.get("displayName").is_some() && nes.get("padActions").is_some());
        assert_eq!(nes["displayRank"], 0, "NES leads the Library filter");
        assert_eq!(nes["desktopNetplay"], "experimental", "our core");
        assert_eq!(psx["desktopNetplay"], "experimental");
        let by_id = |id: &str| {
            json.as_array()
                .unwrap()
                .iter()
                .find(|s| s["id"] == id)
                .unwrap()
        };
        assert_eq!(by_id("lynx")["desktopNetplay"], "experimental");
        assert_eq!(
            by_id("dreamcast")["desktopNetplay"],
            "no",
            "neither core plays online"
        );
        assert!(by_id("snes")["desktopNetplayPlayers"].as_u64().unwrap() >= 2);
        assert_eq!(psx["ownCore"]["id"], "nostyra_psx");
        assert_eq!(psx["ownCore"]["saveFile"], "pcsx-card2.mcd");
        assert_eq!(psx["ownCore"]["sramFile"], "save.srm");
        assert_eq!(by_id("lynx")["ownCore"]["sramFile"], "content.eeprom");
        assert_eq!(by_id("nds")["ownCore"]["unsettledSram"], 1 << 20);
        assert!(by_id("n64")["ownCore"]["unsettledSram"].is_null());
        assert_eq!(by_id("dreamcast")["ownCore"]["hasCardFiles"], true);
        assert_eq!(by_id("psx")["ownCore"]["hasCardFiles"], false);
        assert_eq!(by_id("snes")["ownCore"]["rtcFile"], "rtc.nostyra.bin");
        assert_eq!(by_id("psp")["ownCore"]["id"], "nostyra_psp");
        assert_eq!(by_id("ps2")["ownCore"]["saveFile"], "ps2-card-1.ps2");
        assert_eq!(by_id("gc")["ownCore"]["saveFile"], "gamecube-card-a.raw");
        assert!(by_id("gc")["ownCore"]["wholeSaveFile"].is_null());
        assert!(by_id("wii")["ownCore"]["saveFile"].is_null());
        assert_eq!(by_id("wii")["ownCore"]["wholeSaveFile"], "wii-saves.bin");
        let graphics = &by_id("ps2")["ownCore"]["options"][0];
        assert_eq!(graphics["setting"], "video.graphics");
        assert_eq!(graphics["values"][1][0], "low");
        let options = &by_id("wii")["ownCore"]["options"];
        let own_key = "core_options.nostyra_gamecube_wii_controls";
        assert_eq!(options[0]["setting"], own_key);
        assert_eq!(
            options[0]["values"][2],
            serde_json::json!(["Wii Remote sideways", "Remote sideways"])
        );
        assert_eq!(options[0]["live"], true);
        assert_eq!(by_id("gc")["ownCore"]["options"], serde_json::json!([]));
        let pointers = ["wii", "nds", "gc"].map(|id| by_id(id)["pointer"].clone());
        assert_eq!(
            serde_json::json!(pointers),
            serde_json::json!(["aim", "touch", null])
        );
        assert_eq!(psx["datFile"], "Sony - PlayStation.dat");
        assert_eq!(psx["thumbnailsRepo"], "Sony_-_PlayStation");
    }
}
