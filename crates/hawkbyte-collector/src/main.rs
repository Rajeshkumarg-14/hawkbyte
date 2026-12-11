//! Elevated collector. The only input is `--pipe <name>`; the only output is the pipe.
//! It exits as soon as the pipe closes, so closing the pipe from the app stops it.
#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hawkbyte_collector::Aggregator;
use hawkbyte_core::wire::Message;
use hawkbyte_win::etw::{Capture, EtwError};
use hawkbyte_win::{pipe, process};

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

fn pipe_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    let flag = args.next()?;
    let name = args.next()?;
    if flag != "--pipe" || args.next().is_some() || !pipe::is_valid_name(&name) {
        return None;
    }
    Some(name)
}

fn main() -> ExitCode {
    let Some(name) = pipe_arg() else {
        eprintln!("usage: hawkbyte-collector --pipe <hawkbyte-32hex> (started by Hawkbyte)");
        return ExitCode::from(64);
    };
    let Ok(path) = pipe::client_path(&name) else {
        return ExitCode::from(64);
    };
    let mut out = match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(f) => f,
        Err(_) => return ExitCode::from(65),
    };
    let cap = match Capture::start("HawkbyteCollector", 262_144) {
        Ok(c) => c,
        Err(EtwError::AccessDenied) => return ExitCode::from(77),
        Err(_) => return ExitCode::from(70),
    };

    let mut agg = Aggregator::new(process::image_path, unix_now());
    let mut next = Instant::now() + Duration::from_secs(1);
    loop {
        match cap.events().recv_timeout(Duration::from_millis(200)) {
            Ok(ev) => agg.add(&ev),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return ExitCode::from(70),
        }
        if Instant::now() < next {
            continue;
        }
        next += Duration::from_secs(1);
        if !cap.is_alive() {
            // The trace session was stopped from outside or closed by Windows. Exit so the app
            // sees the pipe close and reports it, instead of idling with nothing to report.
            return ExitCode::from(71);
        }
        let now = unix_now();
        let (parsed, dropped) = cap.counters();
        let mut msgs = agg.drain(now);
        msgs.push(Message::Beat {
            parsed,
            dropped: dropped.saturating_add(agg.dropped_flows),
        });
        for m in msgs {
            let Ok(line) = m.to_line() else { continue };
            if out.write_all(line.as_bytes()).is_err() {
                return ExitCode::SUCCESS; // app closed the pipe: stop
            }
        }
    }
}
