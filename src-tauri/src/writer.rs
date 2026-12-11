//! The only thread that writes to SQLite. Batches writes: every 5 s while the window is open,
//! every 30 s while hidden, so a tray-only Hawkbyte wakes the disk rarely.
//!
//! Recovery behaviour:
//! * A database error (busy, locked, disk full...) keeps the data and retries on the next flush;
//!   memory is capped, and the oldest data is dropped first if the cap is hit.
//! * A batch rejected as invalid does not lose its good samples: they are saved one by one.
//! * If this thread panics it is restarted on a freshly opened database, keeping unsaved data.
//! * On shutdown everything pending is saved and the write-ahead log is folded back in.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hawkbyte_core::db::{Retention, Store};
use hawkbyte_core::error::CoreError;
use hawkbyte_core::model::FlowSample;

use crate::state::{Shared, WriterMsg};

pub const MAX_PENDING: usize = 100_000;
const MAX_PENDING_IFACE: usize = 10_000;
const PRUNE_EVERY: Duration = Duration::from_secs(24 * 3600);
const MAX_RESTARTS: u32 = 5;

struct Iface {
    name: String,
    kind: String,
    ts: i64,
    tx: u64,
    rx: u64,
}

/// Data accepted but not yet saved. Lives outside the worker loop so a panic cannot lose it.
#[derive(Default)]
struct Pending {
    samples: Vec<FlowSample>,
    ifaces: Vec<Iface>,
}

impl Pending {
    /// Append, keeping memory bounded: if the cap is exceeded the oldest samples are dropped.
    fn add_samples(&mut self, mut v: Vec<FlowSample>, shared: &Shared) {
        self.samples.append(&mut v);
        if self.samples.len() > MAX_PENDING {
            let excess = self.samples.len() - MAX_PENDING;
            self.samples.drain(..excess);
            shared.db_errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn add_iface(&mut self, i: Iface) {
        self.ifaces.push(i);
        if self.ifaces.len() > MAX_PENDING_IFACE {
            let excess = self.ifaces.len() - MAX_PENDING_IFACE;
            self.ifaces.drain(..excess);
        }
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

/// Start the writer. `reopen` is the database path used to recover after a panic.
pub fn spawn(
    store: Store,
    rx: Receiver<WriterMsg>,
    shared: Arc<Shared>,
    tz: i64,
    reopen: Option<PathBuf>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("hawkbyte-writer".into())
        .spawn(move || supervise(store, &rx, &shared, tz, reopen.as_deref()))
}

fn supervise(
    store: Store,
    rx: &Receiver<WriterMsg>,
    shared: &Shared,
    tz: i64,
    reopen: Option<&std::path::Path>,
) {
    let mut pending = Pending::default();
    let mut store = Some(store);
    let mut restarts = 0u32;
    while let Some(s) = store.take() {
        let outcome = catch_unwind(AssertUnwindSafe(|| run(s, rx, shared, tz, &mut pending)));
        if outcome.is_ok() {
            return;
        }
        shared.db_errors.fetch_add(1, Ordering::Relaxed);
        shared.storage_ok.store(false, Ordering::Relaxed);
        restarts += 1;
        if restarts > MAX_RESTARTS {
            return; // something is badly wrong; stop rather than loop forever
        }
        store = reopen.and_then(|p| Store::open(p).ok());
    }
}

fn run(
    mut store: Store,
    rx: &Receiver<WriterMsg>,
    shared: &Shared,
    tz: i64,
    pending: &mut Pending,
) {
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
            Ok(WriterMsg::Samples(v)) => pending.add_samples(v, shared),
            Ok(WriterMsg::Iface {
                name,
                kind,
                ts,
                tx,
                rx,
            }) => {
                pending.add_iface(Iface {
                    name,
                    kind,
                    ts,
                    tx,
                    rx,
                });
            }
            Ok(WriterMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => stop = true,
            #[cfg(test)]
            Ok(WriterMsg::TestPanic) => panic!("writer test panic"),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if stop || last_flush.elapsed() >= interval {
            flush(&mut store, pending, tz, shared);
            last_flush = Instant::now();
        }
        if last_prune.is_none_or(|t| t.elapsed() >= PRUNE_EVERY) {
            if store.prune(unix_now(), Retention::default()).is_err() {
                shared.db_errors.fetch_add(1, Ordering::Relaxed);
            }
            last_prune = Some(Instant::now());
        }
        if stop {
            let _ = store.checkpoint(); // fold the write-ahead log back into the main file
            return;
        }
    }
}

fn flush(store: &mut Store, p: &mut Pending, tz: i64, shared: &Shared) {
    let mut healthy = true;

    if !p.samples.is_empty() {
        match store.ingest(&p.samples, tz) {
            Ok(_) => p.samples.clear(),
            // The database is unavailable right now: keep the data and try again next time.
            Err(CoreError::Db(_)) => healthy = false,
            // Something in the batch was rejected: save the good samples one by one.
            Err(_) => {
                for s in std::mem::take(&mut p.samples) {
                    if store.ingest(std::slice::from_ref(&s), tz).is_err() {
                        shared.db_errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    let mut keep = Vec::new();
    for i in p.ifaces.drain(..) {
        match store.record_iface(&i.name, &i.kind, i.ts, i.tx, i.rx) {
            Ok(()) => {}
            Err(CoreError::Db(_)) => {
                healthy = false;
                keep.push(i);
            }
            Err(_) => {
                shared.db_errors.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    p.ifaces = keep;

    shared.storage_ok.store(healthy, Ordering::Relaxed);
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

    fn temp_db(tag: &str) -> (PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("hawkbyte-writer-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("t.db"), dir)
    }

    #[test]
    fn shutdown_flushes_everything_pending() {
        let (path, dir) = temp_db("flush");
        let store = Store::open(&path).unwrap();
        let shared = Arc::new(Shared::new());
        let (tx, rx) = sync_channel(64);
        let h = spawn(store, rx, Arc::clone(&shared), 0, None).unwrap();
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
        assert!(shared.storage_ok.load(Ordering::Relaxed));
        drop(ro);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_the_sender_also_stops_the_thread() {
        let store = Store::open_memory().unwrap();
        let (tx, rx) = sync_channel(4);
        let h = spawn(store, rx, Arc::new(Shared::new()), 0, None).unwrap();
        drop(tx);
        h.join().unwrap();
    }

    #[test]
    fn one_bad_sample_does_not_lose_the_good_ones() {
        let (path, dir) = temp_db("bad");
        let store = Store::open(&path).unwrap();
        let shared = Arc::new(Shared::new());
        let (tx, rx) = sync_channel(64);
        let h = spawn(store, rx, Arc::clone(&shared), 0, None).unwrap();
        let now = unix_now();
        let mut bad = sample(now);
        bad.app_path.clear(); // rejected by the store
        tx.send(WriterMsg::Samples(vec![bad, sample(now), sample(now)]))
            .unwrap();
        tx.send(WriterMsg::Shutdown).unwrap();
        h.join().unwrap();
        assert!(
            shared.db_errors.load(Ordering::Relaxed) >= 1,
            "the bad one is counted"
        );
        let ro = Store::open_readonly(&path).unwrap();
        let r = Range::new(now - 3600, now + 3600).unwrap();
        let apps = ro.usage_by_app(r, 10).unwrap();
        assert_eq!(
            (apps[0].tx, apps[0].rx),
            (2, 4),
            "both good samples survived"
        );
        drop(ro);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_restarts_the_writer_without_losing_pending_data() {
        let (path, dir) = temp_db("panic");
        let store = Store::open(&path).unwrap();
        let shared = Arc::new(Shared::new());
        let (tx, rx) = sync_channel(64);
        let h = spawn(store, rx, Arc::clone(&shared), 0, Some(path.clone())).unwrap();
        let now = unix_now();
        tx.send(WriterMsg::Samples(vec![sample(now)])).unwrap(); // pending, not yet saved
        tx.send(WriterMsg::TestPanic).unwrap();
        tx.send(WriterMsg::Samples(vec![sample(now)])).unwrap(); // after the restart
        tx.send(WriterMsg::Shutdown).unwrap();
        h.join().unwrap();
        assert!(
            shared.db_errors.load(Ordering::Relaxed) >= 1,
            "the panic is counted"
        );
        let ro = Store::open_readonly(&path).unwrap();
        let apps = ro
            .usage_by_app(Range::new(now - 3600, now + 3600).unwrap(), 10)
            .unwrap();
        assert_eq!(
            (apps[0].tx, apps[0].rx),
            (2, 4),
            "data from before and after the panic is saved"
        );
        drop(ro);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_is_kept_and_retried_while_the_database_is_unavailable() {
        let (path, dir) = temp_db("retry");
        let mut store = Store::open(&path).unwrap();
        let shared = Shared::new();
        let mut p = Pending::default();
        let now = unix_now();
        p.add_samples(vec![sample(now), sample(now)], &shared);
        p.add_iface(Iface {
            name: "n".into(),
            kind: "wifi".into(),
            ts: now,
            tx: 5,
            rx: 6,
        });

        // A read-only connection makes every write fail with a database error.
        store
            .connection()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        flush(&mut store, &mut p, 0, &shared);
        assert_eq!(p.samples.len(), 2, "samples are kept for the next attempt");
        assert_eq!(p.ifaces.len(), 1, "interface counters are kept too");
        assert!(
            !shared.storage_ok.load(Ordering::Relaxed),
            "the UI is told storage is failing"
        );

        // The database comes back: the very same data is saved, and the warning clears.
        store
            .connection()
            .execute_batch("PRAGMA query_only=OFF")
            .unwrap();
        flush(&mut store, &mut p, 0, &shared);
        assert!(p.samples.is_empty() && p.ifaces.is_empty());
        assert!(shared.storage_ok.load(Ordering::Relaxed));
        let r = Range::new(now - 3600, now + 3600).unwrap();
        assert_eq!(store.usage_by_app(r, 10).unwrap()[0].rx, 4);
        assert_eq!(store.iface_total(r).unwrap(), (5, 6));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_memory_is_capped_and_drops_the_oldest_first() {
        let shared = Shared::new();
        let mut p = Pending::default();
        let big: Vec<FlowSample> = (0..(MAX_PENDING as i64 + 500)).map(sample).collect();
        p.add_samples(big, &shared);
        assert_eq!(p.samples.len(), MAX_PENDING);
        assert_eq!(p.samples[0].ts, 500, "the 500 oldest were dropped");
        assert!(shared.db_errors.load(Ordering::Relaxed) >= 1);
        for i in 0..(MAX_PENDING_IFACE + 25) {
            p.add_iface(Iface {
                name: "n".into(),
                kind: "k".into(),
                ts: i as i64,
                tx: 1,
                rx: 1,
            });
        }
        assert_eq!(p.ifaces.len(), MAX_PENDING_IFACE);
    }
}
