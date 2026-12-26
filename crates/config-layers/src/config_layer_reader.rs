//! Reads layer files and resolves the effective config for one game. The merge
//! itself works on already-parsed tables ([`resolve_layer_tables_with_warnings`],
//! pure); the file readers (feature `fs`) only load the text.

use std::path::Path;

use toml::Table;

use crate::achievements_config::strip_global_only;
use crate::cloud_config::strip_cloud_section;
use crate::input_binding_schema::defaults_table;
use crate::input_conflicts::resolve_input_conflicts;
use crate::known_key_checks::drop_invalid_keys;
use crate::netplay_config::strip_netplay_section;
use crate::resolved_config_schema::{to_resolved, ResolvedConfig};
use crate::toml_table_deep_merge::deep_merge;
use crate::ConfigError;

/// Parses the text of one layer; `source` names the layer in errors and warnings.
pub fn parse_layer_text(text: &str, source: &Path) -> Result<Table, ConfigError> {
    toml::from_str(text).map_err(|err| ConfigError::Parse {
        path: source.to_path_buf(),
        source: err,
    })
}

/// Merges parsed layers (lowest first, the global layer first; `None` = missing
/// layer) over the built-in defaults: global-only sections (`[achievements]`, `[cloud]`, `[netplay]`) come
/// from the first layer alone, invalid values are dropped (logged via `tracing`),
/// binding conflicts are resolved and returned as warnings. `system_actions` = the
/// pad actions that reach the game (`None` for no-game views).
pub fn resolve_layer_tables_with_warnings(
    layers: Vec<(&Path, Option<Table>)>,
    system_actions: Option<&[&str]>,
) -> (ResolvedConfig, Vec<String>) {
    let mut config = merge_layer_tables(defaults_table(), layers);
    let warnings = resolve_input_conflicts(&mut config.input, system_actions);
    (config, warnings)
}

/// All of [`resolve_layer_tables_with_warnings`] but the binding conflicts, over `merged`.
fn merge_layer_tables(mut merged: Table, layers: Vec<(&Path, Option<Table>)>) -> ResolvedConfig {
    for (index, (source, layer)) in layers.into_iter().enumerate() {
        let Some(mut layer) = layer else { continue };
        if index > 0 {
            strip_global_only(&mut layer, source);
            strip_cloud_section(&mut layer, source);
            strip_netplay_section(&mut layer, source);
        }
        drop_invalid_keys(&mut layer, source);
        deep_merge(&mut merged, layer);
    }
    to_resolved(merged)
}

/// What the core and the system of a game add to its layers: the pad actions, for binding
/// conflicts, and a default of the core.
#[cfg(feature = "fs")]
#[derive(Debug, Clone)]
pub struct GameRules {
    /// The ones that reach the core that plays it: only these take part in conflicts.
    pub core: Vec<&'static str>,
    /// The ones that some core of its system knows. They can be bound whichever core plays.
    pub system: Vec<&'static str>,
    /// `rewind.buffer_mb` where no layer sets it (`None`: the built-in default).
    pub rewind_buffer_mb: Option<u32>,
}

#[cfg(feature = "fs")]
impl GameRules {
    fn defaults(&self) -> Table {
        let mut table = defaults_table();
        if let Some(size) = self.rewind_buffer_mb {
            let rewind = Table::from_iter([("buffer_mb".to_owned(), size.into())]);
            table.insert("rewind".to_owned(), rewind.into());
        }
        table
    }
}

/// One layer file as a raw table; `Ok(None)` when the file does not exist.
#[cfg(feature = "fs")]
pub(crate) fn read_layer_table(path: &Path) -> Result<Option<Table>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_layer_text(&text, path).map(Some),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ConfigError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Merges every layer (global → system → core → game) over the built-in
/// defaults. Never fails: unreadable or non-TOML layers are skipped and invalid
/// values dropped, each with a warning naming the file. Binding conflicts are
/// resolved and only logged (the runner needs no warning list). `system_actions`
/// = the pad actions that reach the game (`None` for no-game views), see
/// [`resolve_input_conflicts`].
#[cfg(feature = "fs")]
pub fn resolve_config(
    paths: &crate::ConfigLayerPaths,
    system_actions: Option<&[&str]>,
) -> ResolvedConfig {
    let (config, warnings) = resolve_config_with_warnings(paths, system_actions);
    for warning in warnings {
        tracing::warn!("input binding conflict: {warning}");
    }
    config
}

/// [`resolve_config`] plus the binding-conflict warnings (launcher shows them).
#[cfg(feature = "fs")]
pub fn resolve_config_with_warnings(
    paths: &crate::ConfigLayerPaths,
    system_actions: Option<&[&str]>,
) -> (ResolvedConfig, Vec<String>) {
    resolve_layers_with_warnings(&paths.lowest_first(), system_actions)
}

/// [`resolve_config_with_warnings`] for a game (`None`: of an unknown system). Actions that
/// only other cores of its system know keep the inputs they have there, so that the
/// Controls editor can show and change them.
#[cfg(feature = "fs")]
pub fn resolve_game_config_with_warnings(
    paths: &crate::ConfigLayerPaths,
    rules: Option<&GameRules>,
) -> (ResolvedConfig, Vec<String>) {
    let Some(rules) = rules else {
        return resolve_config_with_warnings(paths, None);
    };
    let GameRules { core, system, .. } = rules;
    let layers = read_layer_tables(&paths.lowest_first());
    let mut config = merge_layer_tables(rules.defaults(), layers);
    let mut others = config.input.clone();
    let warnings = resolve_input_conflicts(&mut config.input, Some(core));
    resolve_input_conflicts(&mut others, Some(system));
    for &action in system.iter().filter(|action| !core.contains(action)) {
        let shown = &mut config.input;
        shown.keyboard.extend(others.keyboard.remove_entry(action));
        shown.gamepad.extend(others.gamepad.remove_entry(action));
    }
    (config, warnings)
}

/// What applies to a game without settings of its own. Binding conflicts stay.
#[cfg(feature = "fs")]
pub fn resolve_without_game_layer(
    paths: &crate::ConfigLayerPaths,
    rules: Option<&GameRules>,
) -> ResolvedConfig {
    let defaults = rules.map_or_else(defaults_table, GameRules::defaults);
    let [lower @ .., _game] = paths.lowest_first();
    merge_layer_tables(defaults, read_layer_tables(&lower))
}

/// Resolves any layer stack (lowest first, the global layer first) over the
/// defaults layer, e.g. only `[global]` for the launcher's no-game Settings view.
/// Unreadable or non-TOML layers are skipped with a warning.
#[cfg(feature = "fs")]
pub fn resolve_layers_with_warnings(
    layers: &[&Path],
    system_actions: Option<&[&str]>,
) -> (ResolvedConfig, Vec<String>) {
    resolve_layer_tables_with_warnings(read_layer_tables(layers), system_actions)
}

/// The layer files as raw tables; one that cannot be read is skipped with a warning.
#[cfg(feature = "fs")]
fn read_layer_tables<'a>(layers: &[&'a Path]) -> Vec<(&'a Path, Option<Table>)> {
    layers
        .iter()
        .map(|path| {
            let table = read_layer_table(path).unwrap_or_else(|err| {
                tracing::warn!("config layer skipped: {err}");
                None
            });
            (*path, table)
        })
        .collect()
}
