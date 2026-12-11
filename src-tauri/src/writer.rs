//! The only thread that writes to SQLite. Batches writes: every 5 s while the window is open,
//! every 30 s while hidden, so a tray-only Hawkbyte wakes the disk rarely.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hawkbyte_core::db::{Retention, Store};
use hawkbyte_core::model::FlowSample;

use crate::state::{Shared, WriterMsg};

const MAX_PENDING: usize = 100_000;
const PRUNE_EVERY: Duration = Duration::from_secs(24 * 3600);

struct Iface {
    name: String,
    kind: String,
    ts: i64,
    tx: u64,
    rx: u64,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

pub fn spawn(
    mut store: Store,
    rx: Receiver<WriterMsg>,
    shared: Arc<Shared>,
    tz: i64,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("hawkbyte-writer".into())
        .spawn(move || {
            let mut samples: Vec<FlowSample> = Vec::new();
            let mut ifaces: Vec<Iface> = Vec::new();
            let mut last_flush = Instant::now();
            let mut last_prune: Option<Instant> = None;
            loop {
                let interval = if shared.window_open.load(Ordering::Relaxed) {
                    Duration::from_secs(5)
                } else {
                    Duration::from_secs(30)
                };
                let mut stop = false;
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(WriterMsg::Samples(mut v)) => {
                        if samples.len() + v.len() > MAX_PENDING {
                            shared.db_errors.fetch_add(1, Ordering::Relaxed); // shed load instead of growing
                        } else {
                            samples.append(&mut v);
                        }
                    }
                    Ok(WriterMsg::Iface {
                        name,
                        kind,
                        ts,
                        tx,
                        rx,
                    }) => ifaces.push(Iface {
                        name,
                        kind,
                        ts,
                        tx,
                        rx,
                    }),
                    Ok(WriterMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => stop = true,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if stop || last_flush.elapsed() >= interval {
                    flush(&mut store, &mut samples, &mut ifaces, tz, &shared);
                    last_flush = Instant::now();
                }
                if last_prune.is_none_or(|t| t.elapsed() >= PRUNE_EVERY) {
                    if store.prune(unix_now(), Retention::default()).is_err() {
                        shared.db_errors.fetch_add(1, Ordering::Relaxed);
                    }
                    last_prune = Some(Instant::now());
                }
                if stop {
                    break;
                }
            }
        })
}

fn flush(
    store: &mut Store,
    samples: &mut Vec<FlowSample>,
    ifaces: &mut Vec<Iface>,
    tz: i64,
    shared: &Shared,
) {
    if !samples.is_empty() && store.ingest(samples, tz).is_err() {
        shared.db_errors.fetch_add(1, Ordering::Relaxed);
    }
    samples.clear();
    for i in ifaces.drain(..) {
        if store
            .record_iface(&i.name, &i.kind, i.ts, i.tx, i.rx)
            .is_err()
        {
            shared.db_errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hawkbyte_core::model::Range;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::mpsc::sync_channel;

    fn sample(ts: i64) -> FlowSample {
        FlowSample {
            app_path: r"C:\apps\a.exe".into(),
            app_name: "a.exe".into(),
            remote_ip: IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
            proto: 6,
            remote_port: 443,
            network_name: "n".into(),
            network_kind: "wifi".into(),
            tx: 1,
            rx: 2,
            ts,
        }
    }

    #[test]
    fn shutdown_flushes_everything_pending() {
        let dir = std::env::temp_dir().join(format!("hawkbyte-writer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let store = Store::open(&path).unwrap();
        let shared = Arc::new(Shared::new());
        let (tx, rx) = sync_channel(64);
        let h = spawn(store, rx, Arc::clone(&shared), 0).unwrap();
        let now = unix_now();
        tx.send(WriterMsg::Samples(vec![sample(now), sample(now)]))
            .unwrap();
        tx.send(WriterMsg::Iface {
            name: "n".into(),
            kind: "wifi".into(),
            ts: now,
            tx: 10,
            rx: 20,
        })
        .unwrap();
        tx.send(WriterMsg::Shutdown).unwrap();
        h.join().unwrap();

        let ro = Store::open_readonly(&path).unwrap();
        let r = Range::new(now - 3600, now + 3600).unwrap();
        let apps = ro.usage_by_app(r, 10).unwrap();
        assert_eq!((apps[0].tx, apps[0].rx), (2, 4));
        assert_eq!(ro.iface_total(r).unwrap(), (10, 20));
        assert_eq!(shared.db_errors.load(Ordering::Relaxed), 0);
        drop(ro);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_the_sender_also_stops_the_thread() {
        let store = Store::open_memory().unwrap();
        let (tx, rx) = sync_channel(4);
        let h = spawn(store, rx, Arc::new(Shared::new()), 0).unwrap();
        drop(tx);
        h.join().unwrap();
    }

    #[test]
    fn bad_samples_count_as_errors_without_killing_the_thread() {
        let dir = std::env::temp_dir().join(format!("hawkbyte-writer-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let store = Store::open(&path).unwrap();
        let shared = Arc::new(Shared::new());
        let (tx, rx) = sync_channel(64);
        let h = spawn(store, rx, Arc::clone(&shared), 0).unwrap();
        let mut bad = sample(unix_now());
        bad.app_path.clear(); // rejected by the store
        tx.send(WriterMsg::Samples(vec![bad])).unwrap();
        tx.send(WriterMsg::Samples(vec![sample(unix_now())]))
            .unwrap();
        tx.send(WriterMsg::Shutdown).unwrap();
        h.join().unwrap();
        assert!(shared.db_errors.load(Ordering::Relaxed) >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
