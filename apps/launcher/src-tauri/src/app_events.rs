//! Events pushed to the UI. Names are mirrored in `src/api/tauri-events.ts`.

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[cfg(not(mobile))]
pub const SCAN_PROGRESS: &str = "scan-progress";
pub const SCAN_FINISHED: &str = "scan-finished";
/// A game that somebody waits for is being read for the first time: `{ gameId, done, total }`
/// bytes (`content_hashing`).
pub const GAME_READ_PROGRESS: &str = "game-read-progress";
/// Nobody waits for that game any more (read, failed or cancelled): `{ gameId }`.
pub const GAME_READ_ENDED: &str = "game-read-ended";
/// A game listed before it was read has its content id now: `{ gameId }`. Its title may have
/// changed, and its saves and settings can be found.
pub const GAME_IDENTIFIED: &str = "game-identified";
pub const CORE_DOWNLOAD_PROGRESS: &str = "core-download-progress";
pub const CORE_DOWNLOAD_FINISHED: &str = "core-download-finished";
/// Play used the default core because the chosen one is not available here:
/// `core_fallback_notice::CoreFallbackNotice` (once per system and core per app run).
pub const CORE_FALLBACK_NOTICE: &str = "core-fallback-notice";
/// The cloud sync may have changed the core chosen for some systems (no payload).
pub const CORE_CHOICES_CHANGED: &str = "core-choices-changed";
pub const SESSION_STARTED: &str = "session-started";
pub const SESSION_LAUNCH_TIMEOUT: &str = "session-launch-timeout";
pub const SESSION_ENDED: &str = "session-ended";
pub const ARTWORK_PROGRESS: &str = "artwork-progress";
pub const ARTWORK_UPDATED: &str = "artwork-updated";
pub const ARTWORK_FINISHED: &str = "artwork-finished";
/// Settings → Data folder move: `{ done, total }` files copied (the app restarts after).
pub const DATA_FOLDER_MOVE_PROGRESS: &str = "data-folder-move-progress";
/// A game's achievement snapshot changed (set loaded / unlock): `{ gameId }`.
pub const ACHIEVEMENTS_CHANGED: &str = "achievements-changed";
/// The stored RetroAchievements login was rejected and deleted (no payload).
pub const RA_LOGGED_OUT: &str = "ra-logged-out";
/// Cloud pass progress (startup, Sync now, "for all"): `{ done, total }` units.
pub const CLOUD_SYNC_PROGRESS: &str = "cloud-sync-progress";
/// Cloud status / a game's sync state changed: `{ gameId? }` (refetch `cloud_status`).
pub const CLOUD_STATUS_CHANGED: &str = "cloud-status-changed";
/// After a game exits: `{ gameId, syncId, result }` (`null` while syncing).
pub const CLOUD_POST_SESSION_SYNC: &str = "cloud-post-session-sync";
/// Browser sign-in started, waiting for the redirect (HTTP providers, phases 04–06).
#[allow(dead_code)]
pub const CLOUD_SIGN_IN_WAITING: &str = "cloud-sign-in-waiting";
/// Window close held until a cloud job ends (≤ 15 s + a running apply pass).
pub const CLOUD_CLOSING_WAIT: &str = "cloud-closing-wait";
/// Online session news from the runner: `{ gameId, event, … }` (`NetplayEvent`
/// fields; never a room code, token or address — M20 phase 04).
pub const NETPLAY_EVENT: &str = "netplay-event";

/// Live scan state; also returned by `get_scan_progress` for late subscribers.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressPayload {
    pub folder_path: String,
    pub files_total: usize,
    pub files_done: usize,
    pub current_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameReadProgressPayload {
    pub game_id: i64,
    pub done: u64,
    pub total: u64,
}

/// End of a scan over all folders.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanFinishedPayload {
    pub added: usize,
    pub updated: usize,
    pub missing: usize,
    pub relinked: usize,
    pub skipped: usize,
    pub failed_files: usize,
    /// Why files were not added (first `MAX_SCAN_PROBLEMS`; `failed_files` counts all).
    pub failures: Vec<ScanProblem>,
    /// What to know about games that were added (first `MAX_SCAN_PROBLEMS`).
    pub notes: Vec<ScanProblem>,
    pub cancelled: bool,
    /// A folder that could not be scanned at all (e.g. drive unplugged).
    pub error: Option<String>,
}

/// Scan problems listed in the "files not added" dialog at most.
pub const MAX_SCAN_PROBLEMS: usize = 100;

/// One file a scan could not add, or has a note about, with a readable reason.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProblem {
    pub path: String,
    pub reason: String,
}

/// Live artwork job state; also returned by `get_artwork_progress`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkProgressPayload {
    pub done: usize,
    pub total: usize,
    pub current_title: Option<String>,
}

/// End of an artwork job (counts are per image kind, summed over rerun passes).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkFinishedPayload {
    pub cached: usize,
    pub not_found: usize,
    pub failed: usize,
    /// Offline / network trouble: nothing stored, retried by the next job.
    pub transient: usize,
    /// The user cancelled (a dead-network stop is not a cancel).
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreDownloadProgressPayload {
    pub core_id: &'static str,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreDownloadFinishedPayload {
    pub core_id: &'static str,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPayload {
    pub game_id: i64,
}

/// A finished game session; `error` set when the runner failed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEndedPayload {
    pub game_id: i64,
    pub error: Option<SessionErrorPayload>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionErrorPayload {
    pub kind: runner_session::SessionErrorKind,
    /// Readable sentence for the toast.
    pub message: String,
    /// Runner error / stderr tail, for "details".
    pub detail: String,
}

/// One runner netplay event of the running game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetplayEventPayload {
    pub game_id: i64,
    #[serde(flatten)]
    pub event: ipc_protocol::NetplayEvent,
}

/// Emits to all windows; a failed emit (window closing) is only logged.
pub fn emit<P: Serialize + Clone>(app: &AppHandle, event: &str, payload: P) {
    if let Err(err) = app.emit(event, payload) {
        tracing::warn!(event, %err, "cannot emit event");
    }
}
