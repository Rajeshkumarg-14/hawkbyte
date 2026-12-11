//! Data-cap budgets (for example a hotspot quota): period boundaries and threshold evaluation.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::timeutil::{civil_from_days, day_start_ts, days_from_civil, days_in_month, local_day};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Day,
    /// Weeks start on Monday (local time).
    Week,
    /// Months start on `reset_day` (1-28), matching how carriers bill.
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub cap_bytes: u64,
    pub period: Period,
    pub reset_day: u32,
}

impl Budget {
    pub fn new(cap_bytes: u64, period: Period, reset_day: u32) -> Result<Self> {
        if cap_bytes == 0 {
            return Err(CoreError::Invalid("cap must be greater than zero"));
        }
        if !(1..=28).contains(&reset_day) {
            return Err(CoreError::Invalid("reset day must be 1 to 28"));
        }
        Ok(Self {
            cap_bytes,
            period,
            reset_day,
        })
    }
}

/// `[start, end)` of the budget period containing `now_ts`, as UTC unix seconds.
pub fn period_bounds(now_ts: i64, tz_offset_secs: i64, b: &Budget) -> (i64, i64) {
    let today = local_day(now_ts, tz_offset_secs);
    let (start_day, end_day) = match b.period {
        Period::Day => (today, today + 1),
        Period::Week => {
            // 1970-01-01 was a Thursday, so (day + 3) mod 7 is 0 for Monday.
            let since_monday = (today + 3).rem_euclid(7);
            (today - since_monday, today - since_monday + 7)
        }
        Period::Month => {
            let (y, m, d) = civil_from_days(today);
            let (sy, sm) = if d >= b.reset_day {
                (y, m)
            } else {
                prev_month(y, m)
            };
            let (ey, em) = next_month(sy, sm);
            (anchor(sy, sm, b.reset_day), anchor(ey, em, b.reset_day))
        }
    };
    (
        day_start_ts(start_day, tz_offset_secs),
        day_start_ts(end_day, tz_offset_secs),
    )
}

fn anchor(y: i64, m: u32, reset_day: u32) -> i64 {
    // reset_day <= 28 so it exists in every month; min() guards future validation changes.
    days_from_civil(y, m, reset_day.min(days_in_month(y, m)))
}

fn prev_month(y: i64, m: u32) -> (i64, u32) {
    if m == 1 {
        (y - 1, 12)
    } else {
        (y, m - 1)
    }
}

fn next_month(y: i64, m: u32) -> (i64, u32) {
    if m == 12 {
        (y + 1, 1)
    } else {
        (y, m + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Status {
    pub used: u64,
    pub cap: u64,
    /// Whole percent used (not clamped, so 130 means 30% over).
    pub percent: u32,
    /// Highest warning threshold reached, if any.
    pub crossed: Option<u8>,
    pub over: bool,
}

/// Compare usage to the cap. `warn_pcts` need not be sorted; values above 100 are ignored.
pub fn evaluate(used: u64, cap: u64, warn_pcts: &[u8]) -> Result<Status> {
    if cap == 0 {
        return Err(CoreError::Invalid("cap must be greater than zero"));
    }
    let pct = (u128::from(used) * 100 / u128::from(cap)).min(u128::from(u32::MAX)) as u32;
    let crossed = warn_pcts
        .iter()
        .copied()
        .filter(|p| *p <= 100 && u32::from(*p) <= pct)
        .max();
    Ok(Status {
        used,
        cap,
        percent: pct,
        crossed,
        over: used >= cap,
    })
}

/// Stable key so one alert fires once per threshold per period.
pub fn dedupe_key(network_id: i64, period_start: i64, threshold: u8) -> String {
    format!("budget:{network_id}:{period_start}:{threshold}")
}

/// Parse "50,80,100" into a validated list (1-100, at most 8 entries).
pub fn parse_warn_pcts(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let v: u8 = part
            .parse()
            .map_err(|_| CoreError::Invalid("warning percent must be a number"))?;
        if !(1..=100).contains(&v) {
            return Err(CoreError::Invalid("warning percent must be 1 to 100"));
        }
        out.push(v);
    }
    if out.len() > 8 {
        return Err(CoreError::Invalid("at most 8 warning thresholds"));
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IST: i64 = 19_800;

    fn ts(y: i64, m: u32, d: u32, h: i64) -> i64 {
        days_from_civil(y, m, d) * 86_400 + h * 3600
    }

    #[test]
    fn validates_budget() {
        assert!(Budget::new(1, Period::Day, 1).is_ok());
        assert!(Budget::new(0, Period::Day, 1).is_err());
        assert!(Budget::new(1, Period::Month, 0).is_err());
        assert!(Budget::new(1, Period::Month, 29).is_err());
    }

    #[test]
    fn day_period_uses_local_midnight() {
        let b = Budget::new(10, Period::Day, 1).unwrap();
        // 2026-12-10 20:00 UTC is 2026-12-11 01:30 IST -> IST day 11
        let (s, e) = period_bounds(ts(2026, 12, 10, 20), IST, &b);
        assert_eq!(s, ts(2026, 12, 11, 0) - IST);
        assert_eq!(e - s, 86_400);
    }

    #[test]
    fn week_starts_monday() {
        let b = Budget::new(10, Period::Week, 1).unwrap();
        // 2026-12-10 is a Thursday; Monday is 2026-12-07
        let (s, e) = period_bounds(ts(2026, 12, 10, 12), 0, &b);
        assert_eq!(s, ts(2026, 12, 7, 0));
        assert_eq!(e, ts(2026, 12, 14, 0));
        // Monday itself stays in its own week
        let (s2, _) = period_bounds(ts(2026, 12, 7, 0), 0, &b);
        assert_eq!(s2, ts(2026, 12, 7, 0));
        // Sunday belongs to the week that started the Monday before
        let (s3, _) = period_bounds(ts(2026, 12, 13, 23), 0, &b);
        assert_eq!(s3, ts(2026, 12, 7, 0));
    }

    #[test]
    fn month_reset_day_before_and_after() {
        let b = Budget::new(10, Period::Month, 15).unwrap();
        // before the 15th: period began last month
        let (s, e) = period_bounds(ts(2026, 12, 10, 0), 0, &b);
        assert_eq!(s, ts(2026, 11, 15, 0));
        assert_eq!(e, ts(2026, 12, 15, 0));
        // on the 15th: new period starts that day
        let (s, e) = period_bounds(ts(2026, 12, 15, 0), 0, &b);
        assert_eq!(s, ts(2026, 12, 15, 0));
        assert_eq!(e, ts(2027, 1, 15, 0));
    }

    #[test]
    fn month_crosses_year_both_ways() {
        let b = Budget::new(10, Period::Month, 20).unwrap();
        let (s, e) = period_bounds(ts(2027, 1, 5, 0), 0, &b);
        assert_eq!(s, ts(2026, 12, 20, 0));
        assert_eq!(e, ts(2027, 1, 20, 0));
        let (s, e) = period_bounds(ts(2026, 12, 25, 0), 0, &b);
        assert_eq!(s, ts(2026, 12, 20, 0));
        assert_eq!(e, ts(2027, 1, 20, 0));
    }

    #[test]
    fn month_reset_day_28_works_in_february() {
        let b = Budget::new(10, Period::Month, 28).unwrap();
        let (s, e) = period_bounds(ts(2027, 2, 28, 5), 0, &b);
        assert_eq!(s, ts(2027, 2, 28, 0));
        assert_eq!(e, ts(2027, 3, 28, 0));
        let (s, e) = period_bounds(ts(2028, 3, 1, 0), 0, &b); // leap year
        assert_eq!(s, ts(2028, 2, 28, 0));
        assert_eq!(e, ts(2028, 3, 28, 0));
    }

    #[test]
    fn periods_are_contiguous() {
        for period in [Period::Day, Period::Week, Period::Month] {
            let b = Budget::new(10, period, 9).unwrap();
            let mut t = ts(2026, 1, 1, 0);
            for _ in 0..800 {
                let (s, e) = period_bounds(t, IST, &b);
                assert!(s <= t && t < e, "{period:?} {t}");
                let (s2, _) = period_bounds(e, IST, &b);
                assert_eq!(s2, e, "next period must start where this ends");
                t += 86_400 + 3607;
            }
        }
    }

    #[test]
    fn evaluate_thresholds() {
        let w = [50, 80, 100];
        let s = evaluate(0, 1000, &w).unwrap();
        assert_eq!((s.percent, s.crossed, s.over), (0, None, false));
        let s = evaluate(499, 1000, &w).unwrap();
        assert_eq!(s.crossed, None);
        let s = evaluate(500, 1000, &w).unwrap();
        assert_eq!(s.crossed, Some(50));
        let s = evaluate(850, 1000, &w).unwrap();
        assert_eq!(s.crossed, Some(80));
        let s = evaluate(1000, 1000, &w).unwrap();
        assert_eq!((s.crossed, s.over), (Some(100), true));
        let s = evaluate(1300, 1000, &w).unwrap();
        assert_eq!((s.percent, s.over), (130, true));
    }

    #[test]
    fn evaluate_edge_cases() {
        assert!(evaluate(1, 0, &[50]).is_err());
        let s = evaluate(u64::MAX, 1, &[50]).unwrap();
        assert!(s.over);
        assert_eq!(s.percent, u32::MAX);
        let s = evaluate(60, 100, &[200, 50]).unwrap();
        assert_eq!(s.crossed, Some(50), "thresholds above 100 are ignored");
    }

    #[test]
    fn warn_pct_parsing() {
        assert_eq!(parse_warn_pcts("80, 50,100,50").unwrap(), vec![50, 80, 100]);
        assert_eq!(parse_warn_pcts("").unwrap(), Vec::<u8>::new());
        assert!(parse_warn_pcts("0").is_err());
        assert!(parse_warn_pcts("101").is_err());
        assert!(parse_warn_pcts("abc").is_err());
        assert!(parse_warn_pcts("1,2,3,4,5,6,7,8,9").is_err());
    }

    #[test]
    fn dedupe_key_is_stable_per_period_and_threshold() {
        assert_eq!(dedupe_key(3, 100, 80), dedupe_key(3, 100, 80));
        assert_ne!(dedupe_key(3, 100, 80), dedupe_key(3, 200, 80));
        assert_ne!(dedupe_key(3, 100, 80), dedupe_key(3, 100, 100));
    }

    #[test]
    fn budget_json_rejects_unknown_fields() {
        let ok: std::result::Result<Budget, _> =
            serde_json::from_str(r#"{"cap_bytes":5,"period":"month","reset_day":1}"#);
        assert!(ok.is_ok());
        let bad: std::result::Result<Budget, _> =
            serde_json::from_str(r#"{"cap_bytes":5,"period":"month","reset_day":1,"x":1}"#);
        assert!(bad.is_err());
    }
}
