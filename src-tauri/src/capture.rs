//! Full per-app capture: starts the elevated collector and reads its private pipe.
//!
//! Flow: create the pipe (first instance, random name) -> ask Windows to start the collector
//! elevated (UAC prompt) -> wait for it to connect -> check the connecting process really is
//! the one we started -> read validated lines until stopped.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use hawkbyte_core::wire::{into_sample, Message};
use hawkbyte_win::elevate::{self, Elevated};
use hawkbyte_win::pipe::{self, PipeServer};
use hawkbyte_win::WinError;

use crate::lines::LineSplitter;
use crate::state::{lock, AppState, Beat, CaptureState, Shared, WriterMsg};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const COLLECTOR_EXE: &str = "hawkbyte-collector.exe";

pub struct Handle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(JoinHandle::is_finished)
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

/// `owner` is the raw handle of the window that asked, so the UAC prompt comes to the front.
pub fn start(st: &AppState, owner: Option<isize>) -> Result<(), String> {
    let mut slot = lock(&st.capture);
    if slot.as_ref().is_some_and(|h| !h.is_finished()) {
        return Ok(()); // already running
    }
    *slot = None;
    let exe = collector_path(&st.exe)?;

    st.shared.set_capture(CaptureState::Starting);
    let name = pipe::random_name().map_err(|e| fail(&st.shared, &e))?;
    let server = PipeServer::create(&name).map_err(|e| fail(&st.shared, &e))?;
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
    let shared = Arc::clone(&st.shared);
    let writer = st.writer.clone();
    let stop2 = Arc::clone(&stop);
    let join = std::thread::Builder::new()
        .name("hawkbyte-pipe-reader".into())
        .spawn(move || read_loop(server, child, &name, &stop2, &shared, &writer))
        .map_err(|_| {
            fail(
                &st.shared,
                &WinError::Invalid("could not start the reader thread"),
            )
        })?;
    *slot = Some(Handle {
        stop,
        join: Some(join),
    });
    Ok(())
}

pub fn stop(st: &AppState) {
    let handle = lock(&st.capture).take();
    if let Some(mut h) = handle {
        h.stop.store(true, Ordering::Relaxed);
        if let Some(j) = h.join.take() {
            let _ = j.join();
        }
    }
    st.shared.set_capture(CaptureState::Off);
}

fn fail(shared: &Shared, e: &WinError) -> String {
    shared.set_capture(CaptureState::Error);
    format!("Could not start capture ({e}).")
}

fn read_loop(
    mut server: PipeServer,
    child: Elevated,
    name: &str,
    stop: &AtomicBool,
    shared: &Shared,
    writer: &std::sync::mpsc::SyncSender<WriterMsg>,
) {
    // Watchdog: if the collector never connects, wake the blocked accept().
    let connected = Arc::new(AtomicBool::new(false));
    {
        let connected = Arc::clone(&connected);
        let name = name.to_owned();
        let _ = std::thread::Builder::new()
            .name("hawkbyte-pipe-watchdog".into())
            .spawn(move || {
                std::thread::sleep(CONNECT_TIMEOUT);
                if !connected.load(Ordering::Relaxed) {
                    PipeServer::unblock(&name);
                }
            });
    }
    if server.accept().is_err() || stop.load(Ordering::Relaxed) {
        shared.set_capture(if stop.load(Ordering::Relaxed) {
            CaptureState::Off
        } else {
            CaptureState::Error
        });
        return;
    }
    connected.store(true, Ordering::Relaxed);
    if server.client_pid().ok() != Some(child.pid()) {
        shared.set_capture(CaptureState::Error); // something else connected: refuse its data
        return;
    }
    shared.set_capture(CaptureState::Running);

    let mut splitter = LineSplitter::default();
    let mut buf = [0u8; 4096];
    loop {
        match server.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => match splitter.push(&buf[..n]) {
                Ok(lines) => {
                    for line in lines {
                        handle_line(&line, shared, writer);
                    }
                }
                Err(_) => {
                    shared.set_capture(CaptureState::Error);
                    return;
                }
            },
            Err(_) => {
                shared.set_capture(CaptureState::Error);
                return;
            }
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
    }
    // Dropping `server` closes the pipe, which makes the collector exit on its next write.
    shared.set_capture(if stop.load(Ordering::Relaxed) {
        CaptureState::Off
    } else {
        CaptureState::Error
    });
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
            name: "RK's M55".into(),
            kind: "wifi".into(),
            metered: false,
        });
        let (tx, rx) = sync_channel(8);
        handle_line(&flow_line(), &shared, &tx);
        match rx.try_recv().unwrap() {
            WriterMsg::Samples(v) => {
                assert_eq!(v.len(), 1);
                assert_eq!(v[0].network_name, "RK's M55");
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
}
