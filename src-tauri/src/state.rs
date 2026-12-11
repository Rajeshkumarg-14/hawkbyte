//! Shared state between the window, the tray and the background threads.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use hawkbyte_core::db::SCHEMA_VERSION;
use hawkbyte_core::iprange::GeoDb;
use hawkbyte_core::model::FlowSample;
use serde::Serialize;

use crate::capture::Handle;
use crate::live::LiveState;

pub const AUTOSTART_NAME: &str = "Hawkbyte";

/// Wait for a thread to finish, but never longer than `limit`. Returns true if it finished.
/// A thread stuck in a blocking call must not be able to hang quitting or stopping capture; when
/// this gives up, the handle is dropped (the thread is detached) and the process carries on.
pub fn join_timeout(handle: std::thread::JoinHandle<()>, limit: Duration) -> bool {
    let end = std::time::Instant::now() + limit;
    while !handle.is_finished() {
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let _ = handle.join();
    true
}

/// Lock a mutex even if another thread panicked while holding it: the data is plain status.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureState {
    Off,
    Starting,
    Running,
    Declined,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetInfo {
    pub name: String,
    pub kind: String,
    pub metered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Beat {
    pub parsed: u64,
    pub dropped: u64,
}

#[derive(Debug)]
pub struct StatusData {
    pub capture: CaptureState,
    pub network: Option<NetInfo>,
    pub beat: Option<Beat>,
}

/// What the web view sees.
#[derive(Debug, Serialize)]
pub struct StatusView {
    pub version: &'static str,
    pub capture: CaptureState,
    pub network: Option<NetInfo>,
    pub beat: Option<Beat>,
    pub schema_version: i64,
    /// False while saving to the database keeps failing (disk full, locked...). Data is held and
    /// retried, so this is a warning, not a loss.
    pub storage_ok: bool,
    /// One-time message for the user, for example after a damaged database was replaced.
    pub notice: Option<String>,
}

pub enum WriterMsg {
    /// Test hook: makes the writer thread panic so supervision can be verified.
    #[cfg(test)]
    TestPanic,
    Samples(Vec<FlowSample>),
    Iface {
        name: String,
        kind: String,
        ts: i64,
        tx: u64,
        rx: u64,
    },
    Shutdown,
}

/// Flags and status shared by all threads.
pub struct Shared {
    pub status: Mutex<StatusData>,
    pub window_open: AtomicBool,
    pub quit: AtomicBool,
    pub db_errors: AtomicU64,
    /// Live speed history and per-app rolling window (memory only).
    pub live: Mutex<LiveState>,
    /// True while a capture start is in progress (including the wait for the UAC answer).
    pub starting: AtomicBool,
    /// Whether the last attempt to save to the database worked.
    pub storage_ok: AtomicBool,
    /// Unix seconds of the last line received from the collector (0 = none yet).
    pub last_data: AtomicI64,
    /// A message to show the user once (see `StatusView::notice`).
    pub notice: Mutex<Option<String>>,
    wake: Mutex<()>,
    wake_cv: Condvar,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            status: Mutex::new(StatusData {
                capture: CaptureState::Off,
                network: None,
                beat: None,
            }),
            window_open: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            db_errors: AtomicU64::new(0),
            live: Mutex::new(LiveState::default()),
            starting: AtomicBool::new(false),
            storage_ok: AtomicBool::new(true),
            last_data: AtomicI64::new(0),
            notice: Mutex::new(None),
            wake: Mutex::new(()),
            wake_cv: Condvar::new(),
        }
    }

    /// Interrupt sleeping background threads (window opened, or quitting).
    pub fn wake_all(&self) {
        let _g = lock(&self.wake);
        self.wake_cv.notify_all();
    }

    /// Sleep up to `dur`, or until woken. Returns true if the app is quitting.
    pub fn sleep(&self, dur: Duration) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        if self.quit.load(Relaxed) {
            return true;
        }
        let g = lock(&self.wake);
        let _ = self.wake_cv.wait_timeout(g, dur);
        self.quit.load(Relaxed)
    }

    pub fn set_capture(&self, s: CaptureState) {
        let mut st = lock(&self.status);
        st.capture = s;
        if s != CaptureState::Running {
            st.beat = None;
        }
    }
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AppState {
    pub db_path: PathBuf,
    pub exe: PathBuf,
    pub tz_offset: i64,
    pub writer: SyncSender<WriterMsg>,
    pub shared: Arc<Shared>,
    pub capture: Mutex<Option<Handle>>,
    pub geo: GeoDb,
    /// Background threads to join on exit.
    pub threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl AppState {
    pub fn status_view(&self) -> StatusView {
        let st = lock(&self.shared.status);
        StatusView {
            version: env!("CARGO_PKG_VERSION"),
            capture: st.capture,
            network: st.network.clone(),
            beat: st.beat,
            schema_version: SCHEMA_VERSION,
            storage_ok: self
                .shared
                .storage_ok
                .load(std::sync::atomic::Ordering::Relaxed),
            notice: lock(&self.shared.notice).clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn capture_state_serialises_lowercase_for_the_ui() {
        assert_eq!(
            serde_json::to_string(&CaptureState::Declined).unwrap(),
            "\"declined\""
        );
        assert_eq!(
            serde_json::to_string(&CaptureState::Off).unwrap(),
            "\"off\""
        );
    }

    #[test]
    fn leaving_running_clears_the_beat() {
        let s = Shared::new();
        lock(&s.status).beat = Some(Beat {
            parsed: 5,
            dropped: 0,
        });
        s.set_capture(CaptureState::Running);
        assert!(lock(&s.status).beat.is_some());
        s.set_capture(CaptureState::Off);
        assert!(lock(&s.status).beat.is_none());
    }

    #[test]
    fn sleep_wakes_early_and_reports_quit() {
        let s = Arc::new(Shared::new());
        let s2 = Arc::clone(&s);
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            s2.quit.store(true, Ordering::Relaxed);
            s2.wake_all();
        });
        let started = std::time::Instant::now();
        let quit = s.sleep(Duration::from_secs(10));
        t.join().unwrap();
        assert!(quit);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "must not sleep the full duration"
        );
    }

    #[test]
    fn sleep_returns_immediately_when_already_quitting() {
        let s = Shared::new();
        s.quit.store(true, Ordering::Relaxed);
        let started = std::time::Instant::now();
        assert!(s.sleep(Duration::from_secs(10)));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn join_timeout_returns_quickly_for_finished_threads() {
        let h = std::thread::spawn(|| {});
        assert!(join_timeout(h, Duration::from_secs(5)));
    }

    #[test]
    fn join_timeout_gives_up_on_a_stuck_thread() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let h = std::thread::spawn(move || {
            let _ = rx.recv(); // blocks until released
        });
        let started = std::time::Instant::now();
        assert!(!join_timeout(h, Duration::from_millis(150)));
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "must not wait for the stuck thread"
        );
        drop(tx); // release the detached thread so the test leaves nothing behind
    }

    #[test]
    fn new_state_starts_healthy() {
        let s = Shared::new();
        assert!(s.storage_ok.load(Ordering::Relaxed));
        assert_eq!(s.last_data.load(Ordering::Relaxed), 0);
        assert!(lock(&s.notice).is_none());
    }

    #[test]
    fn poisoned_mutex_is_still_usable() {
        let m = Arc::new(Mutex::new(5));
        let m2 = Arc::clone(&m);
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("poison it");
        })
        .join();
        assert_eq!(*lock(&m), 5);
    }
}
