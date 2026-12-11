//! Samples the active network and its adapter byte counters. Needs no administrator rights.
//!
//! Cost control: while the window is hidden it samples every 10 s and sleeps on a condition
//! variable (no busy loop). After sign-in (`--startup`) it first waits 45 s so it never competes
//! with the boot rush.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hawkbyte_win::net;

use crate::state::{lock, NetInfo, Shared, WriterMsg};

pub const STARTUP_DELAY: Duration = Duration::from_secs(45);
/// One sample per second while someone is looking, so the live speed really is live.
pub const VISIBLE_INTERVAL: Duration = Duration::from_secs(1);
pub const HIDDEN_INTERVAL: Duration = Duration::from_secs(10);

/// Bytes per second over an interval. Intervals shorter than 0.2 s are not trusted (timer jitter).
pub fn rate(bytes: u64, secs: f64) -> f64 {
    if secs < 0.2 {
        0.0
    } else {
        bytes as f64 / secs
    }
}

/// Bytes moved since the previous reading. A counter that went backwards means the adapter
/// was reset, so that interval is ignored instead of producing a huge bogus number.
pub fn delta(prev: (u64, u64), now: (u64, u64)) -> Option<(u64, u64)> {
    (now.0 >= prev.0 && now.1 >= prev.1).then(|| (now.0 - prev.0, now.1 - prev.1))
}

pub fn interval(window_open: bool) -> Duration {
    if window_open {
        VISIBLE_INTERVAL
    } else {
        HIDDEN_INTERVAL
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

pub fn spawn(
    shared: Arc<Shared>,
    writer: SyncSender<WriterMsg>,
    startup: bool,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("hawkbyte-sampler".into())
        .spawn(move || {
            if startup && shared.sleep(STARTUP_DELAY) {
                return;
            }
            let mut last: Option<Last> = None;
            loop {
                // A surprise panic in one reading must not end sampling for good.
                let outcome = catch_unwind(AssertUnwindSafe(|| tick(&shared, &writer, &mut last)));
                if outcome.is_err() {
                    last = None; // counters may be stale; start the next interval fresh
                    shared.db_errors.fetch_add(1, Ordering::Relaxed);
                }
                if shared.sleep(interval(shared.window_open.load(Ordering::Relaxed))) {
                    return;
                }
            }
        })
}

/// (adapter id, counters, when they were read)
type Last = (u128, (u64, u64), Instant);

/// One sampling step: refresh the network, compute the live speed, queue the interval's bytes.
fn tick(shared: &Shared, writer: &SyncSender<WriterMsg>, last: &mut Option<Last>) {
    let active = net::active_network();
    lock(&shared.status).network = active.as_ref().map(|n| NetInfo {
        name: n.name.clone(),
        kind: n.kind.to_owned(),
        metered: n.metered,
    });
    let Some(n) = &active else {
        *last = None;
        lock(&shared.live).push_speed(unix_now(), 0.0, 0.0);
        return;
    };
    // A counter read can fail briefly (adapter changing); the next tick simply tries again.
    let Ok(Some(cur)) = net::interface_octets(n.adapter) else {
        return;
    };
    let at = Instant::now();
    if let Some((adapter, prev, prev_at)) = *last {
        if adapter == n.adapter {
            if let Some((tx, rx)) = delta(prev, cur) {
                let secs = at.duration_since(prev_at).as_secs_f64();
                lock(&shared.live).push_speed(unix_now(), rate(rx, secs), rate(tx, secs));
                if tx + rx > 0 {
                    let msg = WriterMsg::Iface {
                        name: n.name.clone(),
                        kind: n.kind.to_owned(),
                        ts: unix_now(),
                        tx,
                        rx,
                    };
                    if writer.try_send(msg).is_err() {
                        shared.db_errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }
    *last = Some((n.adapter, cur, at));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_is_the_difference() {
        assert_eq!(delta((10, 100), (15, 160)), Some((5, 60)));
        assert_eq!(delta((10, 100), (10, 100)), Some((0, 0)));
    }

    #[test]
    fn counter_reset_is_ignored() {
        assert_eq!(delta((1000, 5000), (10, 20)), None, "adapter restarted");
        assert_eq!(
            delta((10, 5000), (20, 20)),
            None,
            "either counter going backwards"
        );
    }

    #[test]
    fn hidden_sampling_is_slower_than_visible() {
        assert!(interval(false) > interval(true));
        assert_eq!(interval(true), VISIBLE_INTERVAL);
    }

    #[test]
    fn a_live_tick_records_the_current_network_and_a_speed_point() {
        // Runs against this machine's real connection; offline it must still behave.
        let shared = Shared::new();
        let (tx, _rx) = std::sync::mpsc::sync_channel(16);
        let mut last = None;
        tick(&shared, &tx, &mut last);
        let online = lock(&shared.status).network.is_some();
        assert_eq!(
            last.is_some(),
            online,
            "state is kept only while there is a connection"
        );
        std::thread::sleep(Duration::from_millis(300));
        tick(&shared, &tx, &mut last);
        let snap = lock(&shared.live).snapshot(unix_now(), 5);
        assert!(
            !snap.history.is_empty(),
            "a speed point is recorded on every tick that can be measured"
        );
        assert!(snap.rx >= 0.0 && snap.tx >= 0.0);
    }

    #[test]
    fn rate_is_bytes_per_second() {
        assert_eq!(rate(2_000, 1.0), 2_000.0);
        assert_eq!(rate(3_000, 1.5), 2_000.0);
        assert_eq!(rate(0, 1.0), 0.0);
    }

    #[test]
    fn rate_ignores_implausibly_short_intervals() {
        assert_eq!(rate(1_000_000, 0.0), 0.0);
        assert_eq!(rate(1_000_000, 0.05), 0.0);
        assert_eq!(rate(1_000_000, -1.0), 0.0);
    }

    #[test]
    fn visible_sampling_is_once_per_second() {
        assert_eq!(VISIBLE_INTERVAL, Duration::from_secs(1));
    }

    #[test]
    fn startup_delay_is_about_45_seconds() {
        assert_eq!(STARTUP_DELAY, Duration::from_secs(45));
    }
}
