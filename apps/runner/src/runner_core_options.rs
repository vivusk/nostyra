//! Core options the host answers for this session: the registry's fixed options of
//! the loaded core (e.g. PCSX ReARMed memory cards), then hidden `--core-option
//! key=value` overrides (tests force `pcsx_rearmed_bios=HLE`). Every other option
//! keeps the core's default. A netplay room of more than two players adds the
//! core's multitap options (`system_catalog::MultitapSpec`); local play is a "room"
//! of [`LOCAL_PLAYERS`] and never gets them. What the player set in the pause menu
//! ([`chosen_by_player`]) counts for local play alone: a room has the same options for all.

use config_layers::{core_option_layer_key, CoreOptions, ResolvedConfig};
use system_catalog::{
    graphics_option, CoreSpec, PlayerOption, SystemSpec, DEFAULT_NETPLAY_PLAYERS,
};

/// Players of a local session: the core's usual devices and options.
pub const LOCAL_PLAYERS: u8 = DEFAULT_NETPLAY_PLAYERS;

#[cfg_attr(not(test), allow(dead_code))] // the runner resolves per room size
/// Fixed options of `core` with `overrides` applied (same key replaced, new keys
/// appended): what local play answers.
pub fn resolve(core: &CoreSpec, overrides: &[(String, String)]) -> Vec<(String, String)> {
    with_overrides(core.fixed_options.iter(), overrides)
}

/// [`resolve`] for a netplay room of `players` on `system`: the core's multitap
/// options (rooms above 2 players) follow the fixed options, before `overrides`.
/// Every role resolves the same list, so the options hash matches across peers.
pub fn resolve_for_players(
    core: &CoreSpec,
    system: &SystemSpec,
    players: u8,
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let multitap = system_catalog::multitap_options_for(core, system.id, players);
    with_overrides(core.fixed_options.iter().chain(multitap), overrides)
}

fn with_overrides<'a>(
    registry: impl Iterator<Item = &'a (&'static str, &'static str)>,
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = registry
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    for (key, value) in overrides {
        match options.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1.clone_from(value),
            None => options.push((key.clone(), value.clone())),
        }
    }
    options
}

/// Puts the setting "Graphics" among the core options, as the core that plays knows it. A
/// resolution that the player chose counts more.
pub fn apply_graphics_setting(core: &CoreSpec, config: &mut ResolvedConfig) {
    if let Some((key, value)) = graphics_option(core, config.video.graphics.as_str()) {
        let options = &mut config.core_options;
        options.entry(key.into()).or_insert_with(|| value.into());
    }
}

/// Where a layer file keeps the value of `option`.
pub fn layer_key(option: &PlayerOption) -> String {
    option
        .setting
        .map_or_else(|| core_option_layer_key(option.key), str::to_owned)
}

/// The value of `option` among the configured ones; what the core does by itself if none (or
/// one that it does not know) is there.
pub fn player_value(option: &PlayerOption, chosen: &CoreOptions) -> &'static str {
    let chosen = chosen.get(option.key).map(String::as_str);
    option.values[option.position(chosen)].0
}

/// The options of `core` that the player set to something else than the core's own choice.
pub fn chosen_by_player(core: &CoreSpec, chosen: &CoreOptions) -> Vec<(String, String)> {
    let options = core.player_options.iter();
    options
        .map(|option| (option, player_value(option, chosen)))
        .filter(|(option, value)| *value != option.values[0].0)
        .map(|(option, value)| (option.key.to_owned(), value.to_owned()))
        .collect()
}

/// `key=value` CLI argument.
pub fn parse_core_option(arg: &str) -> Result<(String, String), String> {
    match arg.split_once('=') {
        Some((key, value)) if !key.trim().is_empty() => {
            Ok((key.trim().to_owned(), value.trim().to_owned()))
        }
        _ => Err("expected KEY=VALUE".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use system_catalog::{NOSTYRA_N64, PCSX_REARMED, PSX, SNES9X};

    use super::*;

    #[test]
    fn overrides_replace_fixed_options_and_append_new_ones() {
        let fixed = resolve(&PCSX_REARMED, &[]);
        assert!(fixed.contains(&("pcsx_rearmed_memcard1".into(), "libretro".into())));
        let forced = resolve(
            &PCSX_REARMED,
            &[
                ("pcsx_rearmed_bios".into(), "HLE".into()),
                ("pcsx_rearmed_region".into(), "NTSC".into()),
            ],
        );
        assert_eq!(forced.len(), fixed.len() + 1);
        assert!(forced.contains(&("pcsx_rearmed_bios".into(), "HLE".into())));
        assert!(!forced.contains(&("pcsx_rearmed_bios".into(), "auto".into())));
        assert!(resolve(&SNES9X, &[]).is_empty());
    }

    #[test]
    fn multitap_options_only_for_rooms_above_two_players() {
        let room_of = |players, overrides: &[(String, String)]| {
            resolve_for_players(&PCSX_REARMED, &PSX, players, overrides)
        };
        let local = resolve(&PCSX_REARMED, &[]);
        assert_eq!(room_of(LOCAL_PLAYERS, &[]), local, "local play unchanged");
        let room = room_of(4, &[]);
        let tap = ("pcsx_rearmed_multitap".to_owned(), "port 1".to_owned());
        assert_eq!(room.len(), local.len() + 1);
        assert!(room.contains(&tap));
        let forced = ("pcsx_rearmed_multitap".to_owned(), "disabled".to_owned());
        let overridden = room_of(4, std::slice::from_ref(&forced));
        assert!(overridden.contains(&forced) && !overridden.contains(&tap));
    }

    #[test]
    fn only_offered_values_of_this_core_reach_it() {
        let chosen = |key: &str, value: &str| {
            let chosen = CoreOptions::from([(key.to_owned(), value.to_owned())]);
            chosen_by_player(&NOSTYRA_N64, &chosen)
        };
        let pak = "nostyra_n64_pak1";
        let rumble = (pak.to_owned(), "rumble pak".to_owned());
        assert_eq!(chosen(pak, "rumble pak"), [rumble]);
        assert!(chosen(pak, "automatic").is_empty());
        assert!(chosen(pak, "transfer pak").is_empty());
        assert!(chosen("nostyra_nds_drawing_thread", "disabled").is_empty());
    }

    #[test]
    fn parses_key_value_pairs() {
        assert_eq!(
            parse_core_option("pcsx_rearmed_bios=HLE"),
            Ok(("pcsx_rearmed_bios".into(), "HLE".into()))
        );
        assert_eq!(parse_core_option("a=b=c"), Ok(("a".into(), "b=c".into())));
        assert!(parse_core_option("novalue").is_err());
        assert!(parse_core_option("=x").is_err());
    }
}
