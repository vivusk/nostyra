//! Library roots that cannot be checked with Path::is_dir.
pub fn is_document_uri(path: &str) -> bool {
    ["content://", "nostyra-folder://"].iter().any(|scheme| {
        path.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
    })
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
}
