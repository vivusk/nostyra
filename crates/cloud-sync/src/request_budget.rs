//! How long the requests of one job may take.

use std::time::Duration;

use crate::disk::Instant;
use crate::CloudError;

/// Background sync request bound (one chunk / one metadata call).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Pre-play pull request bound (15 s budget overall).
pub const PRE_PLAY_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Slowest link a media transfer (download range / upload chunk) is sized for:
/// 64 KiB/s ≈ 0.5 Mbit/s, so a 5 MiB piece gets 80 s instead of [`REQUEST_TIMEOUT`].
pub const MIN_TRANSFER_BYTES_PER_SEC: u64 = 64 * 1024;

/// Time limits of one logical call: per-request timeout plus an optional retry
/// deadline (the 15 s pre-play budget). Threaded through token refresh so the first
/// call of a pre-play pull cannot outlast the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestBudget {
    pub timeout: Duration,
    pub deadline: Option<Instant>,
}

impl RequestBudget {
    /// Background sync: [`REQUEST_TIMEOUT`] per request, no deadline.
    pub const BACKGROUND: Self = Self {
        timeout: REQUEST_TIMEOUT,
        deadline: None,
    };

    /// Pre-play pull (or best-effort sign-out): [`PRE_PLAY_REQUEST_TIMEOUT`] per
    /// request, nothing runs or sleeps past `deadline`.
    pub fn until(deadline: Instant) -> Self {
        Self {
            timeout: PRE_PLAY_REQUEST_TIMEOUT,
            deadline: Some(deadline),
        }
    }

    /// Per-request timeout clipped to what is left; `Offline` once the budget is spent.
    pub fn request_timeout(&self) -> Result<Duration, CloudError> {
        self.transfer_timeout(0)
    }

    /// [`Self::request_timeout`] for a request moving `bytes` of media (the timeout
    /// covers the whole body). Background: at least `bytes` at
    /// [`MIN_TRANSFER_BYTES_PER_SEC`]; pre-play keeps its short per-request bound.
    pub fn transfer_timeout(&self, bytes: u64) -> Result<Duration, CloudError> {
        let Some(deadline) = self.deadline else {
            let sized = Duration::from_secs(bytes.div_ceil(MIN_TRANSFER_BYTES_PER_SEC));
            return Ok(self.timeout.max(sized));
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(CloudError::Offline);
        }
        Ok(self.timeout.min(left))
    }
}
