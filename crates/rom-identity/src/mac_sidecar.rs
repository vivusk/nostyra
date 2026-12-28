//! Files that macOS leaves beside others on drives of other systems.

/// `name` is an AppleDouble file: on exFAT, FAT and network drives macOS keeps what the file
/// system has no place for (as "downloaded with this browser") in `._<name of the file>`. It
/// has the extension of a game but is none.
pub fn is_mac_sidecar(name: &str) -> bool {
    name.starts_with("._")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_prefix_makes_a_sidecar() {
        assert!(is_mac_sidecar("._Game (USA).iso"));
        for name in ["Game._iso", ".hidden.iso", "_Game.iso", ""] {
            assert!(!is_mac_sidecar(name), "{name}");
        }
    }
}
