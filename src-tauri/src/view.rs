//! Pure view models for the settings and budget screens.

use hawkbyte_core::budget::{self, Budget};
use hawkbyte_core::db::Retention;
use hawkbyte_core::error::Result;
use serde::Serialize;

pub const DEFAULT_WARN_PCTS: [u8; 3] = [50, 80, 100];

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SettingsView {
    pub start_with_windows: bool,
    /// True only if Windows would really run it (not switched off in Startup apps).
    pub start_effective: bool,
    pub minute_days: i64,
    pub hour_days: i64,
    pub geo_rows: usize,
}

pub fn settings_view(
    autostart_entry_exists: bool,
    windows_allows_it: bool,
    geo_rows: usize,
) -> SettingsView {
    let keep = Retention::default();
    SettingsView {
        start_with_windows: autostart_entry_exists,
        start_effective: autostart_entry_exists && windows_allows_it,
        minute_days: keep.minute_days,
        hour_days: keep.hour_days,
        geo_rows,
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct BudgetView {
    pub budget: Option<Budget>,
    pub used: u64,
    pub period_start: i64,
    pub period_end: i64,
    pub percent: u32,
    pub crossed: Option<u8>,
    pub over: bool,
}

/// `used_in` returns `(sent, received)` adapter bytes for `[start, end)`.
pub fn budget_view(
    b: Option<Budget>,
    now: i64,
    tz_offset: i64,
    used_in: impl FnOnce(i64, i64) -> Result<(i64, i64)>,
) -> Result<BudgetView> {
    let Some(b) = b else {
        return Ok(BudgetView {
            budget: None,
            used: 0,
            period_start: now,
            period_end: now,
            percent: 0,
            crossed: None,
            over: false,
        });
    };
    let (start, end) = budget::period_bounds(now, tz_offset, &b);
    let (tx, rx) = used_in(start, end)?;
    let used = u64::try_from(tx.saturating_add(rx)).unwrap_or(0);
    let s = budget::evaluate(used, b.cap_bytes, &DEFAULT_WARN_PCTS)?;
    Ok(BudgetView {
        budget: Some(b),
        used,
        period_start: start,
        period_end: end,
        percent: s.percent,
        crossed: s.crossed,
        over: s.over,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hawkbyte_core::budget::Period;
    use hawkbyte_core::error::CoreError;
    use hawkbyte_core::timeutil::days_from_civil;

    fn now() -> i64 {
        days_from_civil(2026, 12, 10) * 86_400 + 12 * 3600
    }

    #[test]
    fn settings_reflect_windows_veto() {
        assert!(settings_view(true, true, 0).start_effective);
        let vetoed = settings_view(true, false, 0);
        assert!(vetoed.start_with_windows && !vetoed.start_effective);
        let off = settings_view(false, true, 0);
        assert!(!off.start_with_windows && !off.start_effective);
        assert_eq!((off.minute_days, off.hour_days), (14, 90));
    }

    #[test]
    fn no_budget_is_all_zero() {
        let v = budget_view(None, now(), 0, |_, _| {
            panic!("must not query without a budget")
        })
        .unwrap();
        assert_eq!((v.used, v.percent, v.over), (0, 0, false));
        assert!(v.budget.is_none() && v.crossed.is_none());
    }

    #[test]
    fn budget_percentages_and_thresholds() {
        let b = Budget::new(1000, Period::Month, 1).unwrap();
        let v = budget_view(Some(b), now(), 0, |_, _| Ok((100, 700))).unwrap();
        assert_eq!(
            (v.used, v.percent, v.crossed, v.over),
            (800, 80, Some(80), false)
        );
        let over = budget_view(Some(b), now(), 0, |_, _| Ok((600, 600))).unwrap();
        assert_eq!(
            (over.percent, over.crossed, over.over),
            (120, Some(100), true)
        );
    }

    #[test]
    fn queries_the_current_period_only() {
        let b = Budget::new(1000, Period::Month, 15).unwrap();
        let mut seen = (0, 0);
        let v = budget_view(Some(b), now(), 0, |s, e| {
            seen = (s, e);
            Ok((0, 0))
        })
        .unwrap();
        assert_eq!(seen.0, days_from_civil(2026, 11, 15) * 86_400);
        assert_eq!(seen.1, days_from_civil(2026, 12, 15) * 86_400);
        assert_eq!((v.period_start, v.period_end), seen);
    }

    #[test]
    fn negative_or_failing_usage_is_handled() {
        let b = Budget::new(1000, Period::Day, 1).unwrap();
        let v = budget_view(Some(b), now(), 0, |_, _| Ok((-5, -5))).unwrap();
        assert_eq!(v.used, 0);
        let err = budget_view(Some(b), now(), 0, |_, _| Err(CoreError::Invalid("boom")));
        assert!(err.is_err());
    }

    #[test]
    fn budget_view_serialises_for_the_ui() {
        let b = Budget::new(1000, Period::Week, 1).unwrap();
        let v = budget_view(Some(b), now(), 0, |_, _| Ok((1, 1))).unwrap();
        let j = serde_json::to_value(&v).unwrap();
        assert_eq!(j["budget"]["period"], "week");
        assert_eq!(j["budget"]["cap_bytes"], 1000);
        assert!(j["crossed"].is_null());
    }
}
