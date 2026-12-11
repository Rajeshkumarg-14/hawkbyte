//! Samples the active network and its adapter byte counters. Needs no administrator rights.
//!
//! Cost control: while the window is hidden it samples every 10 s and sleeps on a condition
//! variable (no busy loop). After sign-in (`--startup`) it first waits 45 s so it never competes
//! with the boot rush.

use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use hawkbyte_win::net;

use crate::state::{lock, NetInfo, Shared, WriterMsg};

pub const STARTUP_DELAY: Duration = Duration::from_secs(45);
pub const VISIBLE_INTERVAL: Duration = Duration::from_secs(2);
pub const HIDDEN_INTERVAL: Duration = Duration::from_secs(10);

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
            let mut last: Option<(u128, (u64, u64))> = None; // (adapter, counters)
            loop {
                let active = net::active_network();
                lock(&shared.status).network = active.as_ref().map(|n| NetInfo {
                    name: n.name.clone(),
                    kind: n.kind.to_owned(),
                    metered: n.metered,
                });
                if let Some(n) = &active {
                    if let Ok(Some(cur)) = net::interface_octets(n.adapter) {
                        if let Some((adapter, prev)) = last {
                            if adapter == n.adapter {
                                if let Some((tx, rx)) = delta(prev, cur) {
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
                        last = Some((n.adapter, cur));
                    }
                } else {
                    last = None;
                }
                if shared.sleep(interval(shared.window_open.load(Ordering::Relaxed))) {
                    return;
                }
            }
        })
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
    fn startup_delay_is_about_45_seconds() {
        assert_eq!(STARTUP_DELAY, Duration::from_secs(45));
    }
}
