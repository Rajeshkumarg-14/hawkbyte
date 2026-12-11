//! Phase 0 spike: print per-PID bytes each second.
//! Usage (elevated): cargo run -p hawkbyte-win --example etw_probe -- [seconds]
//! Unelevated it must exit with a clear AccessDenied message, never a panic.

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use hawkbyte_win::etw::{Capture, EtwError};
use hawkbyte_win::payload::Direction;

fn main() -> ExitCode {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(15)
        .clamp(1, 600);
    let cap = match Capture::start("HawkbyteProbe", 65_536) {
        Ok(c) => c,
        Err(EtwError::AccessDenied) => {
            eprintln!(
                "AccessDenied: run this from an elevated terminal (expected when not admin)."
            );
            return ExitCode::from(3);
        }
        Err(e) => {
            eprintln!("start failed: {e}");
            return ExitCode::from(2);
        }
    };
    println!("capturing {secs}s ... generate some traffic now");
    let end = Instant::now() + Duration::from_secs(secs);
    let mut next_print = Instant::now() + Duration::from_secs(1);
    let mut win: HashMap<u32, (u64, u64)> = HashMap::new(); // pid -> (tx, rx) this second
    let mut total: HashMap<u32, (u64, u64)> = HashMap::new();
    while Instant::now() < end {
        match cap.events().recv_timeout(Duration::from_millis(200)) {
            Ok(ev) => {
                let b = u64::from(ev.bytes);
                for m in [&mut win, &mut total] {
                    let e = m.entry(ev.pid).or_default();
                    match ev.dir {
                        Direction::Send => e.0 += b,
                        Direction::Recv => e.1 += b,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if Instant::now() >= next_print {
            let mut v: Vec<_> = win.drain().collect();
            v.sort_by_key(|(_, (t, r))| std::cmp::Reverse(t + r));
            let line: Vec<String> = v
                .iter()
                .take(4)
                .map(|(p, (t, r))| format!("pid {p}: tx {t} rx {r}"))
                .collect();
            if !line.is_empty() {
                println!("{}", line.join(" | "));
            }
            next_print += Duration::from_secs(1);
        }
    }
    let (parsed, dropped) = cap.counters();
    let (tx, rx): (u64, u64) = total.values().fold((0, 0), |a, v| (a.0 + v.0, a.1 + v.1));
    println!("--- done: events parsed {parsed}, dropped {dropped}, TOTAL tx {tx} B, rx {rx} B");
    let mut v: Vec<_> = total.into_iter().collect();
    v.sort_by_key(|(_, (t, r))| std::cmp::Reverse(t + r));
    for (pid, (t, r)) in v.iter().take(10) {
        println!("pid {pid}: tx {t} rx {r}");
    }
    ExitCode::SUCCESS
}
