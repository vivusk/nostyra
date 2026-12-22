use cloud_sync::{CloudError, ListEntry};
use serde::{de::DeserializeOwned, Deserialize};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
pub struct Choice {
    pub uri: Option<String>,
}

#[derive(Deserialize)]
pub struct Grant {
    pub identity: String,
    pub label: String,
    pub granted: bool,
    /// iOS only: iCloud has not delivered the folder marker yet.
    #[serde(default)]
    pub downloading: bool,
}

#[derive(Deserialize)]
pub struct Size {
    pub size: u64,
}

#[derive(Deserialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
}

#[derive(Deserialize)]
pub struct Entry {
    name: String,
    dir: bool,
}

impl From<Entry> for ListEntry {
    fn from(entry: Entry) -> Self {
        Self {
            name: entry.name,
            is_dir: entry.dir,
        }
    }
}

pub fn io_error() -> CloudError {
    CloudError::Other("Sync folder I/O failed".into())
}

pub fn decode<T: DeserializeOwned>(value: serde_json::Value) -> Result<T, CloudError> {
    if let Some(code) = value.get("error") {
        return Err(match code.as_str() {
            Some("not_found") => CloudError::NotFound,
            Some("denied") => CloudError::AuthExpired,
            Some("full") => CloudError::QuotaFull,
            Some("timeout") => CloudError::Offline,
            _ => io_error(),
        });
    }
    serde_json::from_value(value).map_err(|_| io_error())
}

pub fn timeout_ms(deadline: Option<Instant>) -> Result<u64, CloudError> {
    let cap = Duration::from_secs(15);
    let left = deadline.map_or(cap, |d| {
        d.saturating_duration_since(Instant::now()).min(cap)
    });
    if left.is_zero() {
        return Err(CloudError::Offline);
    }
    Ok(u64::try_from(left.as_millis()).unwrap_or(1).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_and_timeouts() {
        let err = |code| decode::<Size>(json!({"error":code}));
        assert!(matches!(err("not_found"), Err(CloudError::NotFound)));
        assert!(matches!(err("denied"), Err(CloudError::AuthExpired)));
        assert!(matches!(err("full"), Err(CloudError::QuotaFull)));
        assert!(matches!(err("timeout"), Err(CloudError::Offline)));
        assert!(matches!(err("io"), Err(CloudError::Other(_))));
        assert!(matches!(
            timeout_ms(Some(Instant::now())),
            Err(CloudError::Offline)
        ));
        assert_eq!(timeout_ms(None).ok(), Some(15000));
    }

    #[test]
    fn command_shapes() -> Result<(), CloudError> {
        assert!(decode::<Choice>(json!({"uri":null}))?.uri.is_none());
        let grant: Grant = decode(json!({"identity":"a/b","label":"b","granted":true}))?;
        assert!(grant.granted && grant.label == "b" && grant.identity == "a/b");
        assert!(!grant.downloading);
        let grant: Grant =
            decode(json!({"identity":"","label":"b","granted":false,"downloading":true}))?;
        assert!(grant.downloading && !grant.granted);
        let list: Listing = decode(json!({"entries":[{"name":"a","dir":true}]}))?;
        let entry = ListEntry::from(list.entries.into_iter().next().ok_or_else(io_error)?);
        assert!(entry.is_dir && entry.name == "a");
        assert_eq!(decode::<Size>(json!({"size":42}))?.size, 42);
        assert!(decode::<Listing>(json!({})).is_err());
        Ok(())
    }
}
