//! Full per-app capture: starts the elevated collector and reads its private pipe.
//!
//! Flow: create the pipe (first instance, random name) -> ask Windows to start the collector
//! elevated (UAC prompt) -> wait for it to connect -> check the connecting process really is
//! the one we started -> read validated lines until stopped.
//!
//! Recovery behaviour:
//! * No lock is held while Windows waits for the UAC answer, so quitting never waits for it.
//! * `stop` can always abort a blocked read (the pipe's canceller) and waits only a bounded time.
//! * A watchdog cancels the read if the collector never connects or goes silent.
//! * A panic in the reader is caught and shown as an error instead of a capture stuck on "running".
//! * An errored or stuck capture is cleaned up automatically when the user starts it again.

use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hawkbyte_core::model::Scope;
use hawkbyte_core::wire::{into_sample, Message};
use hawkbyte_win::elevate::{self, Elevated};
use hawkbyte_win::pipe::{self, Canceller, PipeServer};
use hawkbyte_win::WinError;

use crate::lines::LineSplitter;
use crate::state::{join_timeout, lock, AppState, Beat, CaptureState, Shared, WriterMsg};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
/// The collector sends a heartbeat every second; this long without any line means it is stuck.
const STALL_AFTER_SECS: i64 = 20;
const WATCHDOG_TICK: Duration = Duration::from_secs(2);
const STOP_JOIN_LIMIT: Duration = Duration::from_secs(3);
const COLLECTOR_EXE: &str = "hawkbyte-collector.exe";

pub struct Handle {
    stop: Arc<AtomicBool>,
    /// Set by the reader thread as its very last act.
    finished: Arc<AtomicBool>,
    canceller: Canceller,
    join: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
            || self.join.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Ask the reader to stop, abort whatever it is blocked on, and wait a bounded time.
    ///
    /// A cancel only affects I/O that is already pending: if it lands a moment before the reader
    /// enters its blocking read it does nothing. So it is repeated until the reader is done.
    fn shutdown(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let end = Instant::now() + STOP_JOIN_LIMIT;
        while !self.finished.load(Ordering::Acquire) && Instant::now() < end {
            self.canceller.cancel();
            std::thread::sleep(Duration::from_millis(25));
        }
        if let Some(j) = self.join.take() {
            // Finished: collect it. Still stuck after the limit: detach it rather than hang.
            let _ = join_timeout(j, Duration::from_millis(200));
        }
    }
}

/// Clears the "a start is in progress" flag however `start` returns.
struct StartGuard<'a>(&'a AtomicBool);

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The collector must sit next to the app executable (installed per machine, so a normal user
/// cannot replace it).
pub fn collector_path(app_exe: &Path) -> Result<PathBuf, String> {
    let dir = app_exe
        .parent()
        .ok_or("cannot locate the application folder")?;
    let p = dir.join(COLLECTOR_EXE);
    if p.is_file() {
        Ok(p)
    } else {
        Err(
            "The capture helper (hawkbyte-collector.exe) was not found next to Hawkbyte."
                .to_owned(),
        )
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

/// True when data was seen before but nothing has arrived for longer than `limit` seconds.
pub fn is_stalled(now: i64, last_data: i64, limit: i64) -> bool {
    last_data > 0 && now - last_data > limit
}

/// `owner` is the raw handle of the window that asked, so the UAC prompt comes to the front.
pub fn start(st: &AppState, owner: Option<isize>) -> Result<(), String> {
    // Only one start at a time. The flag, not the capture lock, covers the long UAC wait.
    if st.shared.starting.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let _guard = StartGuard(&st.shared.starting);

    // Tidy up a previous capture: leave a healthy one alone, clean up one that errored or stuck.
    let previous = lock(&st.capture).take();
    if let Some(h) = previous {
        let state = lock(&st.shared.status).capture;
        if !h.is_finished() && matches!(state, CaptureState::Running | CaptureState::Starting) {
            *lock(&st.capture) = Some(h);
            return Ok(()); // already running
        }
        h.shutdown();
    }

    let exe = collector_path(&st.exe)?;
    st.shared.set_capture(CaptureState::Starting);
    let name = pipe::random_name().map_err(|e| fail(&st.shared, &e))?;
    let server = PipeServer::create(&name).map_err(|e| fail(&st.shared, &e))?;
    let canceller = server.canceller();
    // May block for as long as the user takes to answer the prompt. No lock is held here.
    let child = match elevate::run_elevated_for(&exe, &format!("--pipe {name}"), owner) {
        Ok(c) => c,
        Err(WinError::ElevationDeclined) => {
            st.shared.set_capture(CaptureState::Declined);
            return Err(
                "The administrator prompt was declined, so full capture was not started."
                    .to_owned(),
            );
        }
        Err(e) => return Err(fail(&st.shared, &e)),
    };

    let stop = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let connected = Arc::new(AtomicBool::new(false));
    st.shared.last_data.store(0, Ordering::Relaxed);

    {
        let (c, s, f, sh, conn) = (
            canceller.clone(),
            Arc::clone(&stop),
            Arc::clone(&finished),
            Arc::clone(&st.shared),
            Arc::clone(&connected),
        );
        let _ = std::thread::Builder::new()
            .name("hawkbyte-pipe-watchdog".into())
            .spawn(move || {
                watchdog(&c, &s, &f, &sh, &conn, WATCHDOG_TICK, CONNECT_TIMEOUT);
            });
    }

    let shared = Arc::clone(&st.shared);
    let writer = st.writer.clone();
    let stop2 = Arc::clone(&stop);
    let finished2 = Arc::clone(&finished);
    let join = std::thread::Builder::new()
        .name("hawkbyte-pipe-reader".into())
        .spawn(move || {
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                read_loop(server, &child, &stop2, &connected, &shared, &writer);
            }));
            if outcome.is_err() {
                shared.set_capture(CaptureState::Error); // never leave it showing "running"
            }
            lock(&shared.live).clear_apps();
            finished2.store(true, Ordering::Release);
        })
        .map_err(|_| {
            fail(
                &st.shared,
                &WinError::Invalid("could not start the reader thread"),
            )
        })?;
    *lock(&st.capture) = Some(Handle {
        stop,
        finished,
        canceller,
        join: Some(join),
    });
    Ok(())
}

pub fn stop(st: &AppState) {
    let handle = lock(&st.capture).take();
    if let Some(h) = handle {
        h.shutdown();
    }
    lock(&st.shared.live).clear_apps();
    st.shared.set_capture(CaptureState::Off);
}

fn fail(shared: &Shared, e: &WinError) -> String {
    shared.set_capture(CaptureState::Error);
    format!("Could not start capture ({e}).")
}

/// Cancels the pipe when the collector never connects or goes silent, so the reader returns and
/// the failure is shown instead of waiting forever. Once it has decided to give up it keeps
/// cancelling every tick until the reader has really finished (a cancel only hits I/O that is
/// already pending, so a single attempt can miss). Exits when the capture ends or the app quits.
fn watchdog(
    canceller: &Canceller,
    stop: &AtomicBool,
    finished: &AtomicBool,
    shared: &Shared,
    connected: &AtomicBool,
    tick: Duration,
    connect_timeout: Duration,
) {
    let started = Instant::now();
    let mut tripped = false;
    loop {
        // Sleep in short steps so a stop, a finished reader or a quit is noticed quickly.
        let until = Instant::now() + tick;
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed)
                || finished.load(Ordering::Acquire)
                || shared.quit.load(Ordering::Relaxed)
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20).min(tick));
        }
        if tripped {
            canceller.cancel();
            continue;
        }
        let state = lock(&shared.status).capture;
        match state {
            CaptureState::Running => {
                let last = shared.last_data.load(Ordering::Relaxed);
                if is_stalled(unix_now(), last, STALL_AFTER_SECS) {
                    shared.set_capture(CaptureState::Error);
                    tripped = true;
                    canceller.cancel();
                }
            }
            CaptureState::Starting => {
                if !connected.load(Ordering::Relaxed) && started.elapsed() > connect_timeout {
                    tripped = true;
                    canceller.cancel();
                }
            }
            _ => return, // off, declined or errored: nothing left to watch
        }
    }
}

fn read_loop(
    mut server: PipeServer,
    child: &Elevated,
    stop: &AtomicBool,
    connected: &AtomicBool,
    shared: &Shared,
    writer: &std::sync::mpsc::SyncSender<WriterMsg>,
) {
    let ended = |stopped: bool| {
        shared.set_capture(if stopped {
            CaptureState::Off
        } else {
            CaptureState::Error
        });
    };
    if server.accept().is_err() || stop.load(Ordering::Relaxed) {
        ended(stop.load(Ordering::Relaxed));
        return;
    }
    connected.store(true, Ordering::Relaxed);
    if server.client_pid().ok() != Some(child.pid()) {
        shared.set_capture(CaptureState::Error); // something else connected: refuse its data
        return;
    }
    shared.last_data.store(unix_now(), Ordering::Relaxed);
    shared.set_capture(CaptureState::Running);

    let mut splitter = LineSplitter::default();
    let mut buf = [0u8; 4096];
    loop {
        match server.read(&mut buf) {
            Ok(0) => break, // the collector closed the pipe (exited or crashed)
            Ok(n) => {
                shared.last_data.store(unix_now(), Ordering::Relaxed);
                match splitter.push(&buf[..n]) {
                    Ok(lines) => {
                        for line in lines {
                            handle_line(&line, shared, writer);
                        }
                    }
                    Err(_) => {
                        shared.set_capture(CaptureState::Error); // protocol violation
                        return;
                    }
                }
            }
            Err(_) => {
                // Aborted by the watchdog or by stop, or a genuine I/O error.
                ended(stop.load(Ordering::Relaxed));
                return;
            }
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
    }
    // Dropping `server` closes the pipe, which makes the collector exit on its next write.
    ended(stop.load(Ordering::Relaxed));
}

fn handle_line(line: &[u8], shared: &Shared, writer: &std::sync::mpsc::SyncSender<WriterMsg>) {
    let Ok(msg) = Message::parse(line) else {
        return; // malformed or out-of-range: ignore, never store
    };
    match &msg {
        Message::Beat { parsed, dropped } => {
            lock(&shared.status).beat = Some(Beat {
                parsed: *parsed,
                dropped: *dropped,
            });
        }
        Message::Flow { .. } => {
            let (name, kind) = {
                let st = lock(&shared.status);
                st.network.as_ref().map_or_else(
                    || ("Unknown network".to_owned(), "other".to_owned()),
                    |n| (n.name.clone(), n.kind.clone()),
                )
            };
            if let Some(sample) = into_sample(&msg, &name, &kind) {
                // "Top apps right now" counts internet traffic only (not LAN).
                if Scope::of(&sample.remote_ip) == Scope::Public {
                    lock(&shared.live).add_flow(
                        sample.ts,
                        &sample.app_path,
                        &sample.app_name,
                        sample.tx,
                        sample.rx,
                    );
                }
                let _ = writer.try_send(WriterMsg::Samples(vec![sample]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::NetInfo;
    use std::sync::mpsc::sync_channel;

    fn flow_line() -> Vec<u8> {
        Message::Flow {
            t: 1_790_000_000,
            path: r"C:\apps\a.exe".into(),
            remote: "1.1.1.1".into(),
            proto: 6,
            rport: 443,
            tx: 1,
            rx: 2,
        }
        .to_line()
        .unwrap()
        .into_bytes()
    }

    #[test]
    fn flow_lines_become_samples_tagged_with_the_active_network() {
        let shared = Shared::new();
        lock(&shared.status).network = Some(NetInfo {
            name: "My Phone Hotspot".into(),
            kind: "wifi".into(),
            metered: false,
        });
        let (tx, rx) = sync_channel(8);
        handle_line(&flow_line(), &shared, &tx);
        match rx.try_recv().unwrap() {
            WriterMsg::Samples(v) => {
                assert_eq!(v.len(), 1);
                assert_eq!(v[0].network_name, "My Phone Hotspot");
                assert_eq!(v[0].app_name, "a.exe");
            }
            _ => panic!("expected samples"),
        }
    }

    #[test]
    fn offline_flows_get_a_placeholder_network() {
        let shared = Shared::new();
        let (tx, rx) = sync_channel(8);
        handle_line(&flow_line(), &shared, &tx);
        match rx.try_recv().unwrap() {
            WriterMsg::Samples(v) => assert_eq!(v[0].network_name, "Unknown network"),
            _ => panic!("expected samples"),
        }
    }

    #[test]
    fn beats_update_status_and_send_nothing() {
        let shared = Shared::new();
        let (tx, rx) = sync_channel(8);
        let line = Message::Beat {
            parsed: 9,
            dropped: 1,
        }
        .to_line()
        .unwrap()
        .into_bytes();
        handle_line(&line, &shared, &tx);
        assert_eq!(
            lock(&shared.status).beat,
            Some(Beat {
                parsed: 9,
                dropped: 1
            })
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn garbage_and_out_of_range_lines_are_ignored() {
        let shared = Shared::new();
        let (tx, rx) = sync_channel(8);
        for bad in [&b"not json"[..], b"{}", b"", br#"{"k":"flow","t":-1,"path":"x","remote":"1.1.1.1","proto":6,"rport":1,"tx":0,"rx":0}"#] {
            handle_line(bad, &shared, &tx);
        }
        assert!(rx.try_recv().is_err());
        assert!(lock(&shared.status).beat.is_none());
    }

    #[test]
    fn full_writer_queue_drops_samples_instead_of_blocking_the_reader() {
        let shared = Shared::new();
        let (tx, rx) = sync_channel(1);
        for _ in 0..50 {
            handle_line(&flow_line(), &shared, &tx); // must never block, even with nobody reading
        }
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn collector_must_exist_next_to_the_app() {
        let dir =
            std::env::temp_dir().join(format!("hawkbyte-collector-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("hawkbyte.exe");
        assert!(collector_path(&app).is_err());
        std::fs::write(dir.join(COLLECTOR_EXE), b"x").unwrap();
        assert_eq!(collector_path(&app).unwrap(), dir.join(COLLECTOR_EXE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stall_detection() {
        assert!(
            !is_stalled(1000, 0, 20),
            "no data yet is the connect timeout's job"
        );
        assert!(!is_stalled(1000, 990, 20));
        assert!(
            !is_stalled(1000, 980, 20),
            "exactly at the limit is still fine"
        );
        assert!(is_stalled(1000, 979, 20));
    }

    #[test]
    fn the_start_guard_always_clears_its_flag() {
        let flag = AtomicBool::new(true);
        {
            let _g = StartGuard(&flag);
            assert!(flag.load(Ordering::Relaxed));
        }
        assert!(!flag.load(Ordering::Relaxed));
    }

    /// A connected pipe whose client then says nothing: what a hung collector looks like.
    fn silent_pipe() -> (PipeServer, std::sync::mpsc::Sender<()>, JoinHandle<()>) {
        let name = pipe::random_name().unwrap();
        let mut server = PipeServer::create(&name).unwrap();
        let path = pipe::client_path(&name).unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let _f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            let _ = held.recv_timeout(Duration::from_secs(20));
        });
        server.accept().unwrap();
        (server, release, client)
    }

    #[test]
    fn shutdown_is_bounded_even_if_the_collector_is_silent() {
        let (mut server, release, client) = silent_pipe();
        let canceller = server.canceller();
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let f2 = Arc::clone(&finished);
        let join = std::thread::spawn(move || {
            // Starts reading a moment late, so the first cancel attempts land before any read is
            // pending: shutdown must keep trying rather than give up after one cancel.
            std::thread::sleep(Duration::from_millis(120));
            let mut b = [0u8; 8];
            let _ = server.read(&mut b); // blocks: nothing is ever sent
            f2.store(true, Ordering::Release);
        });
        let handle = Handle {
            stop,
            finished,
            canceller,
            join: Some(join),
        };
        let started = Instant::now();
        handle.shutdown();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "took {:?}",
            started.elapsed()
        );
        let _ = release.send(());
        client.join().unwrap();
    }

    #[test]
    fn the_watchdog_unsticks_a_silent_collector_and_reports_an_error() {
        let (mut server, release, client) = silent_pipe();
        let shared = Arc::new(Shared::new());
        shared.set_capture(CaptureState::Running);
        shared
            .last_data
            .store(unix_now() - 1_000, Ordering::Relaxed); // silent for a long time
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(true));
        let canceller = server.canceller();
        let (sh, st, fi, co) = (
            Arc::clone(&shared),
            Arc::clone(&stop),
            Arc::clone(&finished),
            Arc::clone(&connected),
        );
        let dog = std::thread::spawn(move || {
            watchdog(
                &canceller,
                &st,
                &fi,
                &sh,
                &co,
                Duration::from_millis(40),
                CONNECT_TIMEOUT,
            );
        });
        let started = Instant::now();
        // The watchdog trips within ~40 ms, before this read is pending: it has to keep cancelling.
        std::thread::sleep(Duration::from_millis(200));
        let mut b = [0u8; 8];
        assert!(
            server.read(&mut b).is_err(),
            "the blocked read must be aborted"
        );
        finished.store(true, Ordering::Release);
        assert!(started.elapsed() < Duration::from_secs(5));
        dog.join().unwrap();
        assert_eq!(lock(&shared.status).capture, CaptureState::Error);
        let _ = release.send(());
        client.join().unwrap();
    }

    #[test]
    fn the_watchdog_gives_up_on_a_collector_that_never_connects() {
        let name = pipe::random_name().unwrap();
        let mut server = PipeServer::create(&name).unwrap();
        let shared = Arc::new(Shared::new());
        shared.set_capture(CaptureState::Starting);
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(false));
        let canceller = server.canceller();
        let (sh, st, fi, co) = (
            Arc::clone(&shared),
            Arc::clone(&stop),
            Arc::clone(&finished),
            Arc::clone(&connected),
        );
        let dog = std::thread::spawn(move || {
            watchdog(
                &canceller,
                &st,
                &fi,
                &sh,
                &co,
                Duration::from_millis(40),
                Duration::from_millis(150),
            );
        });
        let started = Instant::now();
        assert!(
            server.accept().is_err(),
            "accept must be cancelled after the connect timeout"
        );
        finished.store(true, Ordering::Release);
        assert!(started.elapsed() < Duration::from_secs(5));
        dog.join().unwrap();
    }

    #[test]
    fn the_watchdog_exits_promptly_when_stopped() {
        let name = pipe::random_name().unwrap();
        let server = PipeServer::create(&name).unwrap();
        let shared = Arc::new(Shared::new());
        shared.set_capture(CaptureState::Running);
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(true));
        let canceller = server.canceller();
        let (sh, st, fi, co) = (
            Arc::clone(&shared),
            Arc::clone(&stop),
            Arc::clone(&finished),
            Arc::clone(&connected),
        );
        let dog = std::thread::spawn(move || {
            watchdog(
                &canceller,
                &st,
                &fi,
                &sh,
                &co,
                Duration::from_secs(60),
                CONNECT_TIMEOUT,
            );
        });
        stop.store(true, Ordering::Relaxed);
        let started = Instant::now();
        dog.join().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "a long tick must not delay shutdown"
        );
        drop(server);
    }
}
