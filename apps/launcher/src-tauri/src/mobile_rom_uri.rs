//! Library roots that cannot be checked with Path::is_dir, and the names shown for
//! files inside them.
use std::path::Path;

use percent_encoding::percent_decode_str;

pub fn is_document_uri(path: &str) -> bool {
    ["content://", "nostyra-folder://"].iter().any(|scheme| {
        path.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
    })
}

/// File name to show for a stored ROM path. Document URIs keep percent-encoded names
/// (`Ember%20Ronin.gba`); plain paths are shown as they are (a `%` there is literal).
pub fn display_file_name(rom_path: &str) -> String {
    let name = Path::new(rom_path)
        .file_name()
        .map_or_else(|| rom_path.into(), |name| name.to_string_lossy());
    if !is_document_uri(rom_path) {
        return name.into_owned();
    }
    let decoded = percent_decode_str(&name).decode_utf8_lossy();
    // Android encodes the whole document id (`primary:ROMs/Game.gba`) as one segment.
    if rom_path.starts_with("content://") {
        if let Some(last) = decoded.rsplit(['/', ':']).next().filter(|s| !s.is_empty()) {
            return last.to_string();
        }
    }
    decoded.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_roots_only() {
        assert!(is_document_uri("content://provider/root"));
        assert!(is_document_uri("nostyra-folder://id"));
        for path in [
            "nostyra-sync://id",
            "content://",
            "content:///root",
            "/roms",
        ] {
            assert!(!is_document_uri(path));
        }
    }

    #[test]
    fn document_file_names_are_decoded() {
        for (path, name) in [
            ("nostyra-folder://id/RPG/Ember%20Ronin.gba", "Ember Ronin.gba"),
            ("nostyra-folder://id/Pok%C3%A9%20100%25.gb", "Poké 100%.gb"),
            (
                "content://provider/tree/primary%3AROMs/document/primary%3AROMs%2FEmber%20Ronin.gba",
                "Ember Ronin.gba",
            ),
            ("/roms/Literal%20Name.gba", "Literal%20Name.gba"),
        ] {
            assert_eq!(display_file_name(path), name);
        }
    }
}
