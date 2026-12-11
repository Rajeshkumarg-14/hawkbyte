//! Live numbers for the Live page: current speed (from adapter counters, no admin needed) and the
//! apps using the most data right now (from the capture stream, needs full capture).
//!
//! Both are kept in memory only, are bounded, and are cheap: a speed point per sample and a short
//! rolling window per app.

use std::collections::{HashMap, VecDeque};

use serde::Serialize;

/// Seconds of capture data the "top apps right now" rates are averaged over.
pub const WINDOW_SECS: i64 = 8;
/// Speed points kept for the little live chart (about 90 s at one sample per second).
pub const HISTORY: usize = 90;
/// Distinct apps tracked at once; further new apps are ignored until older ones age out.
pub const MAX_APPS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SpeedPoint {
    pub t: i64,
    /// Received bytes per second.
    pub rx: f64,
    /// Sent bytes per second.
    pub tx: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveApp {
    pub name: String,
    pub path: String,
    /// Average received bytes per second over the window.
    pub rx: f64,
    pub tx: f64,
}

#[derive(Debug, Serialize)]
pub struct LiveSnapshot {
    pub rx: f64,
    pub tx: f64,
    pub history: Vec<SpeedPoint>,
    pub top: Vec<LiveApp>,
}

struct AppWindow {
    name: String,
    /// (second, tx, rx), oldest first, one entry per second.
    buckets: VecDeque<(i64, u64, u64)>,
}

#[derive(Default)]
pub struct LiveState {
    speed: VecDeque<SpeedPoint>,
    apps: HashMap<String, AppWindow>,
}

impl LiveState {
    pub fn push_speed(&mut self, t: i64, rx: f64, tx: f64) {
        let clean = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        if self.speed.len() >= HISTORY {
            self.speed.pop_front();
        }
        self.speed.push_back(SpeedPoint {
            t,
            rx: clean(rx),
            tx: clean(tx),
        });
    }

    /// Add traffic of one flow during second `t`. Several flows of one app in the same second add up.
    pub fn add_flow(&mut self, t: i64, path: &str, name: &str, tx: u64, rx: u64) {
        if !self.apps.contains_key(path) && self.apps.len() >= MAX_APPS {
            // Make room by dropping apps that have gone quiet, instead of ignoring new ones forever.
            self.expire(t);
            if self.apps.len() >= MAX_APPS {
                return;
            }
        }
        let app = self
            .apps
            .entry(path.to_owned())
            .or_insert_with(|| AppWindow {
                name: name.to_owned(),
                buckets: VecDeque::new(),
            });
        match app.buckets.back_mut() {
            Some(last) if last.0 == t => {
                last.1 = last.1.saturating_add(tx);
                last.2 = last.2.saturating_add(rx);
            }
            Some(last) if last.0 > t => {} // out-of-order stragglers are ignored
            _ => app.buckets.push_back((t, tx, rx)),
        }
        // Bounded even when nobody is looking: old seconds are dropped as new ones arrive, not only
        // when the Live page asks for a snapshot.
        let cutoff = t - WINDOW_SECS;
        while app.buckets.front().is_some_and(|b| b.0 <= cutoff) {
            app.buckets.pop_front();
        }
    }

    /// Forget everything older than the window relative to `now`, and apps with nothing left.
    fn expire(&mut self, now: i64) {
        let cutoff = now - WINDOW_SECS;
        self.apps.retain(|_, a| {
            while a.buckets.front().is_some_and(|b| b.0 <= cutoff) {
                a.buckets.pop_front();
            }
            !a.buckets.is_empty()
        });
    }

    /// Drop expired data and rank the apps by current rate.
    pub fn snapshot(&mut self, now: i64, top_n: usize) -> LiveSnapshot {
        self.expire(now);
        let mut top: Vec<LiveApp> = self
            .apps
            .iter()
            .map(|(path, a)| {
                let (tx, rx) = a.buckets.iter().fold((0u64, 0u64), |s, b| {
                    (s.0.saturating_add(b.1), s.1.saturating_add(b.2))
                });
                LiveApp {
                    name: a.name.clone(),
                    path: path.clone(),
                    rx: rx as f64 / WINDOW_SECS as f64,
                    tx: tx as f64 / WINDOW_SECS as f64,
                }
            })
            .collect();
        // Largest first; ties broken by path so the order never flickers between refreshes.
        top.sort_by(|a, b| {
            (b.rx + b.tx)
                .total_cmp(&(a.rx + a.tx))
                .then_with(|| a.path.cmp(&b.path))
        });
        top.truncate(top_n);
        let last = self.speed.back().copied();
        LiveSnapshot {
            rx: last.map_or(0.0, |p| p.rx),
            tx: last.map_or(0.0, |p| p.tx),
            history: self.speed.iter().copied().collect(),
            top,
        }
    }

    /// Forget per-app data (capture stopped); speed history stays.
    pub fn clear_apps(&mut self) {
        self.apps.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_snapshot_is_all_zero() {
        let mut s = LiveState::default();
        let snap = s.snapshot(1000, 5);
        assert_eq!((snap.rx, snap.tx), (0.0, 0.0));
        assert!(snap.history.is_empty() && snap.top.is_empty());
    }

    #[test]
    fn speed_uses_the_latest_point_and_keeps_bounded_history() {
        let mut s = LiveState::default();
        for i in 0..(HISTORY as i64 + 30) {
            s.push_speed(i, i as f64, 1.0);
        }
        let snap = s.snapshot(1000, 5);
        assert_eq!(snap.history.len(), HISTORY);
        assert_eq!(snap.rx, (HISTORY as f64 + 29.0));
        assert_eq!(snap.history[0].t, 30, "oldest points are dropped first");
    }

    #[test]
    fn bad_speed_values_become_zero() {
        let mut s = LiveState::default();
        s.push_speed(1, f64::NAN, -5.0);
        s.push_speed(2, f64::INFINITY, 3.0);
        let snap = s.snapshot(10, 5);
        assert_eq!((snap.history[0].rx, snap.history[0].tx), (0.0, 0.0));
        assert_eq!((snap.history[1].rx, snap.history[1].tx), (0.0, 3.0));
    }

    #[test]
    fn rates_are_averaged_over_the_window() {
        let mut s = LiveState::default();
        s.add_flow(100, r"C:\a.exe", "a.exe", 0, 8_000);
        s.add_flow(101, r"C:\a.exe", "a.exe", 0, 8_000);
        let snap = s.snapshot(102, 5);
        assert_eq!(snap.top.len(), 1);
        assert_eq!(snap.top[0].rx, 16_000.0 / WINDOW_SECS as f64);
    }

    #[test]
    fn flows_of_one_app_in_one_second_add_up() {
        let mut s = LiveState::default();
        s.add_flow(100, "p", "a", 5, 10);
        s.add_flow(100, "p", "a", 5, 10);
        let snap = s.snapshot(101, 5);
        assert_eq!((snap.top[0].tx, snap.top[0].rx), (10.0 / 8.0, 20.0 / 8.0));
    }

    #[test]
    fn top_n_is_sorted_largest_first_and_limited() {
        let mut s = LiveState::default();
        for (i, rx) in [100u64, 900, 300, 700, 500, 200, 800].iter().enumerate() {
            s.add_flow(100, &format!("p{i}"), &format!("app{i}"), 0, *rx);
        }
        let snap = s.snapshot(101, 5);
        let names: Vec<&str> = snap.top.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["app1", "app6", "app3", "app4", "app2"]);
    }

    #[test]
    fn ties_do_not_reorder_between_snapshots() {
        let mut s = LiveState::default();
        for p in ["z", "a", "m"] {
            s.add_flow(100, p, p, 0, 100);
        }
        let first: Vec<String> = s
            .snapshot(101, 5)
            .top
            .iter()
            .map(|a| a.path.clone())
            .collect();
        let second: Vec<String> = s
            .snapshot(101, 5)
            .top
            .iter()
            .map(|a| a.path.clone())
            .collect();
        assert_eq!(first, vec!["a", "m", "z"]);
        assert_eq!(first, second);
    }

    #[test]
    fn old_data_ages_out_and_idle_apps_disappear() {
        let mut s = LiveState::default();
        s.add_flow(100, "old", "old", 0, 1_000);
        s.add_flow(120, "new", "new", 0, 1_000);
        let snap = s.snapshot(120 + 1, 5);
        let names: Vec<&str> = snap.top.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["new"]);
        assert!(
            s.snapshot(500, 5).top.is_empty(),
            "everything expires eventually"
        );
    }

    #[test]
    fn out_of_order_and_huge_values_are_safe() {
        let mut s = LiveState::default();
        s.add_flow(100, "p", "a", u64::MAX, u64::MAX);
        s.add_flow(100, "p", "a", u64::MAX, u64::MAX);
        s.add_flow(90, "p", "a", 1, 1); // older than the newest bucket: ignored
        let snap = s.snapshot(101, 5);
        assert!(snap.top[0].rx.is_finite() && snap.top[0].rx > 0.0);
    }

    #[test]
    fn tracked_apps_are_bounded() {
        let mut s = LiveState::default();
        for i in 0..(MAX_APPS + 50) {
            s.add_flow(100, &format!("p{i}"), "x", 0, 1);
        }
        assert_eq!(s.snapshot(101, 10_000).top.len(), MAX_APPS);
    }

    #[test]
    fn memory_stays_bounded_with_nobody_reading_snapshots() {
        // A day of capture with the window closed: add_flow alone must keep the window small.
        let mut s = LiveState::default();
        for t in 0..86_400i64 {
            s.add_flow(t, "p", "a", 1, 1);
        }
        let buckets = s.apps.get("p").map_or(0, |a| a.buckets.len());
        assert!(buckets as i64 <= WINDOW_SECS, "kept {buckets} buckets");
    }

    #[test]
    fn quiet_apps_make_room_for_new_ones_when_full() {
        let mut s = LiveState::default();
        for i in 0..MAX_APPS {
            s.add_flow(100, &format!("old{i}"), "x", 0, 1);
        }
        // much later: the old apps are long quiet, so a new app must still be tracked
        s.add_flow(1_000, "fresh", "fresh", 0, 5);
        let snap = s.snapshot(1_001, 10);
        assert_eq!(snap.top.len(), 1);
        assert_eq!(snap.top[0].path, "fresh");
    }

    #[test]
    fn clearing_apps_keeps_speed_history() {
        let mut s = LiveState::default();
        s.push_speed(1, 5.0, 5.0);
        s.add_flow(1, "p", "a", 0, 100);
        s.clear_apps();
        let snap = s.snapshot(2, 5);
        assert!(snap.top.is_empty());
        assert_eq!(snap.history.len(), 1);
    }

    #[test]
    fn snapshot_serialises_for_the_ui() {
        let mut s = LiveState::default();
        s.push_speed(1, 2.0, 1.0);
        s.add_flow(1, "p", "a", 0, 80);
        let j = serde_json::to_value(s.snapshot(2, 5)).unwrap();
        assert_eq!(j["rx"], 2.0);
        assert_eq!(j["top"][0]["name"], "a");
        assert_eq!(j["history"][0]["t"], 1);
    }
}
