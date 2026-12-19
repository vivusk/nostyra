//! Persist observations across jobs without sleeping inside a sync.
use crate::cloud_index::RepairRef;
use crate::{is_safe_relative_path, CloudSyncError, Rev, SyncContext, SyncUnit};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

/// Both bounds must be reached before requesting repair.
#[derive(Debug, Clone, Copy)]
pub struct LateBlobPolicy {
    /// Broken observations at one manifest revision.
    pub min_attempts: u32,
    /// Time since the first broken observation.
    pub min_wait: Duration,
}

impl LateBlobPolicy {
    /// Give external sync clients time to finish copying a generation.
    pub const FOLDER_CLIENT: Self = Self {
        min_attempts: 3,
        min_wait: Duration::from_secs(600),
    };
}

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    rev: Rev,
    first_seen: u64,
    attempts: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Wait,
    Escalate,
}

fn decide(
    previous: Option<State>,
    rev: &Rev,
    now: u64,
    policy: LateBlobPolicy,
) -> (Decision, State) {
    let mut state = previous
        .filter(|s| &s.rev == rev && s.first_seen <= now)
        .unwrap_or_else(|| State {
            rev: rev.clone(),
            first_seen: now,
            attempts: 0,
        });
    state.attempts = state.attempts.saturating_add(1);
    let decision = if state.attempts >= policy.min_attempts
        && Duration::from_secs(now - state.first_seen) >= policy.min_wait
    {
        Decision::Escalate
    } else {
        Decision::Wait
    };
    (decision, state)
}

pub(crate) fn observe(
    ctx: &SyncContext<'_>,
    unit: &SyncUnit,
    rev: Option<&Rev>,
    broken: &[RepairRef],
) -> Result<bool, CloudSyncError> {
    let (Some(policy), Some(rev)) = (ctx.provider.late_blob_policy(), rev) else {
        return Ok(false);
    };
    if broken.iter().any(|item| !is_safe_relative_path(&item.blob)) {
        return Ok(false);
    }
    let path = ctx.bases.late_blob_path(unit);
    let previous = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(CloudSyncError::io(&path, e)),
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (decision, state) = decide(previous, rev, now, policy);
    let bytes = serde_json::to_vec(&state).map_err(|source| CloudSyncError::Json {
        what: "late blob state",
        source,
    })?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| CloudSyncError::io(dir, e))?;
    }
    config_layers::write_atomically(&path, &bytes).map_err(|e| CloudSyncError::io(path, e))?;
    Ok(decision == Decision::Wait)
}

pub(crate) fn clear_on_success(
    ctx: &SyncContext<'_>,
    unit: &SyncUnit,
) -> Result<(), CloudSyncError> {
    if ctx.provider.late_blob_policy().is_none() {
        return Ok(());
    }
    let path = ctx.bases.late_blob_path(unit);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(CloudSyncError::io(path, e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "late_blob_wait_tests.rs"]
mod tests;
