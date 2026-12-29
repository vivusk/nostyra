//! What the page asks and what it gets back. The page's side is `cloud-messages.ts`.

use serde::{Deserialize, Serialize};

/// The signed-in account and the settings that count for every request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Tells apart what was synced with one destination from what was with another.
    pub account_id: String,
    /// Shown on other devices ("Cloud (Chrome on macOS, …)").
    pub device_name: String,
    pub sync_states: bool,
}

/// What syncs as one: a game, or the core chosen per system.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UnitRef {
    Game {
        system: String,
        sha1: String,
        /// Its save folder in the Data folder (`saves/snes/Game [1234ABCD]`).
        dir: String,
    },
    CoreChoices,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictAnswer {
    KeepLocal,
    UseRemote,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    /// Is the sync folder there, and can it be written?
    Check,
    /// Which of the units have something to do. Answers with their places in the list.
    Changed {
        session: Session,
        units: Vec<UnitRef>,
    },
    /// Is there something here that the cloud does not have? Asks only this device.
    Pending { session: Session, unit: UnitRef },
    Sync {
        session: Session,
        unit: UnitRef,
        /// Nothing is uploaded now.
        before_play: bool,
        choice: Option<ConflictAnswer>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Answer {
    Ready,
    Changed {
        units: Vec<usize>,
    },
    Pending {
        pending: bool,
    },
    Synced {
        /// Files of this device were replaced or removed.
        changed_here: bool,
    },
    /// Unreachable, too slow or stopped: later.
    Offline,
    Conflict {
        files: Vec<String>,
        /// Unix seconds, as are all times here.
        local_time: Option<i64>,
        remote_time: Option<i64>,
        remote_device: Option<String>,
    },
    Skipped {
        reason: String,
    },
    SignIn,
}
