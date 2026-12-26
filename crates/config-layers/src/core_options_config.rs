//! `[core_options]` section: options of the emulator cores that the player set in the pause
//! menu, as `<libretro option key> = "<value>"`. The keys are the cores' own, so nothing here
//! checks them: the runner takes only what the registry offers for the core that plays
//! (`system_catalog::PlayerOption`).

use std::collections::BTreeMap;
use std::path::Path;

use toml::{Table, Value};

/// Section name of the core options.
pub const CORE_OPTIONS_SECTION: &str = "core_options";

/// The core options by libretro key.
pub type CoreOptions = BTreeMap<String, String>;

/// Dotted key of a core option in a layer file.
pub fn core_option_layer_key(option: &str) -> String {
    format!("{CORE_OPTIONS_SECTION}.{option}")
}

/// Drops what is not text from one raw layer (a value of another type would make the whole
/// merged config unreadable), warning with the layer's path.
pub(crate) fn drop_invalid_core_options(layer: &mut Table, source: &Path) {
    match layer.get_mut(CORE_OPTIONS_SECTION) {
        None => {}
        Some(Value::Table(options)) => options.retain(|key, value| {
            if !value.is_str() {
                tracing::warn!(layer = %source.display(), %key, %value,
                    "core option is not text; ignored");
            }
            value.is_str()
        }),
        Some(_) => {
            tracing::warn!(layer = %source.display(), section = CORE_OPTIONS_SECTION,
                "config section is not a table; ignored");
            layer.remove(CORE_OPTIONS_SECTION);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code: panics are the failure signal

    use super::*;
    use crate::{parse_layer_text, resolve_layer_tables_with_warnings, ResolvedConfig};

    fn resolve(layers: &[&str]) -> ResolvedConfig {
        let source = Path::new("layer.toml");
        let layers = layers.iter();
        let tables = layers.map(|text| (source, Some(parse_layer_text(text, source).unwrap())));
        resolve_layer_tables_with_warnings(tables.collect(), None).0
    }

    #[test]
    fn higher_layers_win_key_by_key() {
        let config = resolve(&[
            "[core_options]\na = \"1\"\nb = \"1\"",
            "[core_options]\nb = \"2\"",
        ]);
        let expected = [("a", "1"), ("b", "2")].map(|(k, v)| (k.to_string(), v.to_string()));
        assert_eq!(config.core_options, CoreOptions::from(expected));
    }

    #[test]
    fn a_broken_option_costs_only_itself() {
        let video = "[video]\nscaling = \"integer\"\n";
        let config = resolve(&[&format!("{video}[core_options]\na = 1\nb = \"x\"")]);
        assert_eq!(config.video.scaling, crate::VideoScaling::Integer);
        assert_eq!(config.core_options.keys().collect::<Vec<_>>(), ["b"]);
        let config = resolve(&[&format!("core_options = 3\n{video}")]);
        assert_eq!(config.video.scaling, crate::VideoScaling::Integer);
        assert!(config.core_options.is_empty());
    }
}
