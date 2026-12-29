//! Cloud saves of the web edition: the rules, the transfers and the checks are those of
//! [`cloud_sync`], which the desktop app and the phones run as well. The page's worker sends
//! one request at a time as JSON ([`Request`]) and gets JSON back; files and folders are
//! reached through `web-disk`. Which games there are, when to sync and what the settings say
//! is the page's part (`apps/launcher/src/backend/web/cloud`).

mod requests;
mod sync_jobs;

#[cfg(target_arch = "wasm32")]
mod console_log;
#[cfg(target_arch = "wasm32")]
mod wasm_entry;

pub use requests::{Answer, Request, Session, UnitRef};
pub use sync_jobs::{answer, Roots};
