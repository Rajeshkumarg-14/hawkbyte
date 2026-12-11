//! Spike detection: is this hour's usage unusually high compared with the app's own history?

use serde::Serialize;

/// Minimum number of historical hours before a spike verdict is trusted.
pub const MIN_HISTORY: usize = 24;
/// Default: more than 3x the app's 95th percentile hour...
pub const DEFAULT_MULTIPLIER: u64 = 3;
/// ...and at least 100 MB, so tiny apps do not raise alarms.
pub const DEFAULT_FLOOR_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    Normal,
    /// `ratio_x10` is current / p95 times ten (so 35 means 3.5x).
    Spike {
        ratio_x10: u64,
    },
    InsufficientHistory,
}

/// 95th percentile by nearest rank. Returns `None` for empty input.
pub fn p95(history: &[u64]) -> Option<u64> {
    if history.is_empty() {
        return None;
    }
    let mut v = history.to_vec();
    v.sort_unstable();
    let rank = (v.len() * 95).div_ceil(100).max(1);
    v.get(rank - 1).copied()
}

pub fn check(current: u64, history: &[u64], multiplier: u64, floor_bytes: u64) -> Verdict {
    if history.len() < MIN_HISTORY {
        return Verdict::InsufficientHistory;
    }
    let Some(base) = p95(history) else {
        return Verdict::InsufficientHistory;
    };
    let limit = base.saturating_mul(multiplier.max(1));
    if current > limit && current >= floor_bytes {
        let ratio = current
            .saturating_mul(10)
            .checked_div(base)
            .unwrap_or(u64::MAX);
        Verdict::Spike { ratio_x10: ratio }
    } else {
        Verdict::Normal
    }
}

pub fn check_default(current: u64, history: &[u64]) -> Verdict {
    check(current, history, DEFAULT_MULTIPLIER, DEFAULT_FLOOR_BYTES)
}

/// A first connection by an app is noteworthy unless the app is brand new to a fresh install
/// (during the quiet period every app looks "new").
pub fn is_new_app_alert(first_seen_ts: i64, install_ts: i64, now_ts: i64, quiet_secs: i64) -> bool {
    now_ts - install_ts >= quiet_secs && now_ts - first_seen_ts < 3600
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn flat(n: usize, v: u64) -> Vec<u64> {
        vec![v; n]
    }

    #[test]
    fn p95_nearest_rank() {
        assert_eq!(p95(&[]), None);
        assert_eq!(p95(&[7]), Some(7));
        let v: Vec<u64> = (1..=100).collect();
        assert_eq!(p95(&v), Some(95));
        assert_eq!(p95(&[5, 1, 3]), Some(5));
    }

    #[test]
    fn needs_history() {
        assert_eq!(
            check_default(10_000 * MB, &flat(23, MB)),
            Verdict::InsufficientHistory
        );
        assert_eq!(
            check_default(10_000 * MB, &[]),
            Verdict::InsufficientHistory
        );
    }

    #[test]
    fn detects_big_spike() {
        let h = flat(48, 20 * MB);
        match check_default(500 * MB, &h) {
            Verdict::Spike { ratio_x10 } => assert_eq!(ratio_x10, 250),
            other => panic!("expected spike, got {other:?}"),
        }
    }

    #[test]
    fn small_apps_do_not_alarm() {
        let h = flat(48, MB / 10);
        assert_eq!(
            check_default(50 * MB, &h),
            Verdict::Normal,
            "below the 100 MB floor"
        );
    }

    #[test]
    fn normal_variation_is_normal() {
        let h = flat(48, 100 * MB);
        assert_eq!(
            check_default(250 * MB, &h),
            Verdict::Normal,
            "2.5x is below 3x"
        );
        assert_eq!(
            check_default(300 * MB, &h),
            Verdict::Normal,
            "exactly 3x is not above it"
        );
        assert!(matches!(check_default(301 * MB, &h), Verdict::Spike { .. }));
    }

    #[test]
    fn zero_history_baseline_does_not_divide_by_zero() {
        let h = flat(48, 0);
        assert_eq!(
            check_default(200 * MB, &h),
            Verdict::Spike {
                ratio_x10: u64::MAX
            }
        );
    }

    #[test]
    fn one_past_outlier_does_not_hide_spikes() {
        let mut h = flat(47, 10 * MB);
        h.push(5_000 * MB); // single huge hour is the top 2%: p95 ignores it
        assert!(matches!(check_default(400 * MB, &h), Verdict::Spike { .. }));
    }

    #[test]
    fn new_app_alert_respects_quiet_period() {
        let install = 1_000_000;
        // inside quiet period -> never alert
        assert!(!is_new_app_alert(
            install + 100,
            install,
            install + 200,
            86_400
        ));
        // after quiet period, app seen for the first time just now -> alert
        let now = install + 90_000;
        assert!(is_new_app_alert(now - 10, install, now, 86_400));
        // after quiet period, app first seen long ago -> no alert
        assert!(!is_new_app_alert(now - 7200, install, now, 86_400));
    }
}
