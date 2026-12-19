//! Private journal for documents without atomic replace.
use super::document_folder_scratch::local;
use crate::{sha256_hex, CloudError};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs, io, path::Path};

#[derive(serde::Serialize, serde::Deserialize)]
struct Intent {
    path: String,
    prev_sha: Option<String>,
    new_sha: String,
    bytes: String,
    // An ignored truncate leaves exactly the old suffix after the new bytes.
    // A different suffix could be another writer's commit.
    untruncated_sha: Option<String>,
}
fn invalid(e: impl std::fmt::Display) -> CloudError {
    CloudError::Other(e.to_string())
}

pub(super) fn record(
    file: &Path,
    path: &str,
    prev: Option<Vec<u8>>,
    new: &[u8],
) -> Result<(), CloudError> {
    let untruncated_sha = prev
        .as_ref()
        .filter(|old| old.len() > new.len())
        .map(|old| sha256_hex(&[new, &old[new.len()..]].concat()));
    let intent = Intent {
        path: path.into(),
        prev_sha: prev.as_deref().map(sha256_hex),
        new_sha: sha256_hex(new),
        bytes: STANDARD.encode(new),
        untruncated_sha,
    };
    let data = serde_json::to_vec(&intent).map_err(invalid)?;
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(local)?;
    }
    config_layers::write_atomically(file, &data).map_err(local)
}

pub(super) fn recover(
    file: &Path,
    path: &str,
    read: impl FnOnce() -> Result<Option<Vec<u8>>, CloudError>,
    import: impl FnOnce(&[u8]) -> Result<(), CloudError>,
) -> Result<(), CloudError> {
    let data = match fs::read(file) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(local(e)),
    };
    let intent: Intent = serde_json::from_slice(&data).map_err(invalid)?;
    let bytes = STANDARD.decode(intent.bytes).map_err(invalid)?;
    if intent.path != path || sha256_hex(&bytes) != intent.new_sha {
        return Err(invalid("invalid write intent"));
    }
    if needs_replay(
        &intent.new_sha,
        intent.prev_sha.as_deref(),
        intent.untruncated_sha.as_deref(),
        &bytes,
        read()?.as_deref(),
    ) {
        // A failed replay must never look like a missing manifest to the sync planner.
        import(&bytes).map_err(|error| match error {
            CloudError::NotFound => invalid("document unavailable during write recovery"),
            other => other,
        })?;
    }
    fs::remove_file(file).map_err(local)
}

fn needs_replay(
    new: &str,
    prev: Option<&str>,
    mixed: Option<&str>,
    bytes: &[u8],
    current: Option<&[u8]>,
) -> bool {
    let Some(current) = current else {
        return prev.is_none();
    };
    let hash = sha256_hex(current);
    hash != new
        && Some(hash.as_str()) != prev
        && (bytes.starts_with(current) || Some(hash.as_str()) == mixed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_decisions() {
        let new = sha256_hex(b"test");
        let old = sha256_hex(b"t");
        let mixed = sha256_hex(b"testold");
        let replay =
            |current: Option<&[u8]>| needs_replay(&new, Some(&old), Some(&mixed), b"test", current);
        for keep in [
            None,
            Some(&b"t"[..]),
            Some(b"test"),
            Some(b"testnew"),
            Some(b"other"),
        ] {
            assert!(!replay(keep));
        }
        for fix in [&b""[..], b"te", b"testold"] {
            assert!(replay(Some(fix)));
        }
        assert!(needs_replay(&new, None, None, b"test", None));
    }
}
