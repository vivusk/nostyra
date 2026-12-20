//! Fixed-bucket microsecond histogram for `retro_run` frame timing benchmarks.
//! Pure math module with no core/host dependencies so desktop `cargo test` always exercises it.

use std::time::Duration;

/// Width of each histogram bucket in microseconds (10 µs = 0.01 ms resolution).
const BUCKET_WIDTH_US: u64 = 10;
/// 10,000 regular buckets cover `[0, 100_000)` µs (0–100 ms); the final bucket counts `>= 100 ms`.
const BUCKET_COUNT: usize = 10_001;

/// Summary snapshot of recorded `retro_run` frame durations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameTimingSummary {
    pub(crate) count: u64,
    pub(crate) mean_us: f64,
    pub(crate) p50_us: u64,
    pub(crate) p95_us: u64,
    pub(crate) p99_us: u64,
    pub(crate) max_us: u64,
    pub(crate) over_budget_count: u64,
    pub(crate) budget_us: u64,
}

/// Fixed-size microsecond histogram with O(1) recording and bounded memory.
pub(crate) struct FrameTimingHistogram {
    buckets: Box<[u32; BUCKET_COUNT]>,
    count: u64,
    total_us: u128,
    max_us: u64,
    over_budget_count: u64,
    budget_us: u64,
}

impl FrameTimingHistogram {
    /// Creates an empty histogram whose frame budget is `1 / fps` seconds in microseconds.
    pub(crate) fn new(fps: f64) -> Self {
        Self {
            buckets: Box::new([0; BUCKET_COUNT]),
            count: 0,
            total_us: 0,
            max_us: 0,
            over_budget_count: 0,
            budget_us: budget_us_from_fps(fps),
        }
    }

    /// Records one `retro_run` execution duration.
    pub(crate) fn record(&mut self, duration: Duration) {
        let us = duration.as_micros().min(u64::MAX as u128) as u64;
        self.record_us(us);
    }

    /// Records one `retro_run` execution duration in microseconds.
    pub(crate) fn record_us(&mut self, duration_us: u64) {
        self.count = self.count.saturating_add(1);
        self.total_us = self.total_us.saturating_add(u128::from(duration_us));
        if duration_us > self.max_us {
            self.max_us = duration_us;
        }
        if self.budget_us > 0 && duration_us > self.budget_us {
            self.over_budget_count = self.over_budget_count.saturating_add(1);
        }
        let bucket = (duration_us / BUCKET_WIDTH_US).min((BUCKET_COUNT - 1) as u64) as usize;
        self.buckets[bucket] = self.buckets[bucket].saturating_add(1);
    }

    /// Computes summary statistics without clearing the histogram.
    pub(crate) fn summary(&self) -> FrameTimingSummary {
        let mean_us = if self.count == 0 {
            0.0
        } else {
            (self.total_us as f64) / (self.count as f64)
        };
        FrameTimingSummary {
            count: self.count,
            mean_us,
            p50_us: self.percentile(50),
            p95_us: self.percentile(95),
            p99_us: self.percentile(99),
            max_us: self.max_us,
            over_budget_count: self.over_budget_count,
            budget_us: self.budget_us,
        }
    }

    /// Returns the current summary and resets all counters for the next window.
    pub(crate) fn take_summary(&mut self) -> FrameTimingSummary {
        let out = self.summary();
        self.reset();
        out
    }

    /// Clears recorded samples while preserving the configured frame budget.
    pub(crate) fn reset(&mut self) {
        self.buckets.fill(0);
        self.count = 0;
        self.total_us = 0;
        self.max_us = 0;
        self.over_budget_count = 0;
    }

    fn percentile(&self, pct: u64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let target_rank = self.count.saturating_mul(pct).div_ceil(100).max(1);
        let mut seen: u64 = 0;
        for (idx, &bucket_count) in self.buckets.iter().enumerate() {
            seen = seen.saturating_add(u64::from(bucket_count));
            if seen >= target_rank {
                if idx == BUCKET_COUNT - 1 {
                    return self.max_us;
                }
                return (idx as u64) * BUCKET_WIDTH_US;
            }
        }
        self.max_us
    }
}

/// Converts a core frame rate into a frame budget in microseconds (defaults to 60 Hz if invalid).
pub(crate) fn budget_us_from_fps(fps: f64) -> u64 {
    let valid_fps = if fps.is_finite() && fps > 1.0 && fps <= 240.0 {
        fps
    } else {
        60.0
    };
    (1_000_000.0 / valid_fps).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_histogram_reports_zeros_with_budget() {
        let hist = FrameTimingHistogram::new(60.0);
        let summary = hist.summary();
        assert_eq!(summary.count, 0);
        assert_eq!(summary.mean_us, 0.0);
        assert_eq!(summary.p50_us, 0);
        assert_eq!(summary.p95_us, 0);
        assert_eq!(summary.p99_us, 0);
        assert_eq!(summary.max_us, 0);
        assert_eq!(summary.over_budget_count, 0);
        assert_eq!(summary.budget_us, 16_667);
    }

    #[test]
    fn known_sequence_percentiles_mean_and_over_budget() {
        // 100 samples: 200, 400, 600, ..., 20_000 µs (NTSC 60 Hz budget = 16_667 µs).
        let mut hist = FrameTimingHistogram::new(60.0);
        for i in 1..=100u64 {
            hist.record_us(i * 200);
        }

        let summary = hist.summary();
        assert_eq!(summary.count, 100);
        // Mean of 200..=20_000 step 200 is 10_100.0 µs.
        assert!((summary.mean_us - 10_100.0).abs() < 1e-6);
        assert_eq!(summary.p50_us, 10_000);
        assert_eq!(summary.p95_us, 19_000);
        assert_eq!(summary.p99_us, 19_800);
        assert_eq!(summary.max_us, 20_000);
        // Values > 16_667 µs: i = 84..=100 -> 17 samples.
        assert_eq!(summary.over_budget_count, 17);
        assert_eq!(summary.budget_us, 16_667);
    }

    #[test]
    fn pal_budget_and_overflow_bucket_handling() {
        let mut hist = FrameTimingHistogram::new(50.0);
        assert_eq!(hist.summary().budget_us, 20_000);

        for _ in 0..98 {
            hist.record(Duration::from_micros(8_000));
        }
        hist.record(Duration::from_micros(15_000));
        hist.record(Duration::from_micros(145_000));

        let summary = hist.summary();
        assert_eq!(summary.count, 100);
        assert_eq!(summary.p50_us, 8_000);
        assert_eq!(summary.p95_us, 8_000);
        assert_eq!(summary.p99_us, 15_000);
        assert_eq!(summary.max_us, 145_000);
        assert_eq!(summary.over_budget_count, 1);
    }

    #[test]
    fn take_summary_resets_counters_but_keeps_budget() {
        let mut hist = FrameTimingHistogram::new(59.94);
        hist.record_us(5_000);
        hist.record_us(20_000);

        let first = hist.take_summary();
        assert_eq!(first.count, 2);
        assert_eq!(first.over_budget_count, 1);
        assert_eq!(first.budget_us, 16_683);

        let after = hist.summary();
        assert_eq!(after.count, 0);
        assert_eq!(after.over_budget_count, 0);
        assert_eq!(after.max_us, 0);
        assert_eq!(after.budget_us, 16_683);
    }

    #[test]
    fn invalid_fps_falls_back_to_60hz_budget() {
        assert_eq!(budget_us_from_fps(0.0), 16_667);
        assert_eq!(budget_us_from_fps(f64::NAN), 16_667);
        assert_eq!(budget_us_from_fps(999.0), 16_667);
    }
}
