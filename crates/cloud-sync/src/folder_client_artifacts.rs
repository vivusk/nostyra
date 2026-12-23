/// Temp files of our atomic writes and desktop-client conflict copies.
pub(crate) fn is_client_artifact(name: &str, pc_lower: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower
        .rsplit_once('.')
        .map_or(lower.as_str(), |(stem, _)| stem);
    lower.ends_with(".tmp")
        || lower.contains("conflicted copy")
        || lower.contains(".sync-conflict-")
        || lower.starts_with(".syncthing.")
        || lower.starts_with("~syncthing~")
        || (!pc_lower.is_empty() && stem.ends_with(&format!("-{pc_lower}")))
}
