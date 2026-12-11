//! End-to-end check of the real pipeline (needs Administrator for ETW):
//!   ETW capture -> pid->exe -> per-second flow samples -> SQLite (WAL) -> read-only reopen
//!   -> app / wifi / app x wifi / drilldown queries, with hard assertions.
//!
//! The test generates its own traffic: it downloads exactly 30,000,000 bytes with curl, so the
//! expected received payload is known. Exit code 0 = PASS, 1 = FAIL, 3 = not elevated.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hawkbyte_core::db::Store;
use hawkbyte_core::model::{FlowSample, Range};
use hawkbyte_win::etw::{Capture, EtwError};
use hawkbyte_win::payload::{Direction, Proto};
use hawkbyte_win::process;

const BODY_BYTES: u64 = 30_000_000;

/// (pid, remote ip, proto, remote port, unix second) -> (tx, rx)
type Agg = HashMap<(u32, IpAddr, u8, u16, i64), (u64, u64)>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

/// SSID of the connected Wi-Fi (from `netsh`), or "unknown".
fn wifi_name() -> String {
    let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .output()
    else {
        return "unknown".into();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("SSID") && !l.starts_with("SSID name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

struct Check {
    failures: Vec<String>,
}

impl Check {
    fn that(&mut self, ok: bool, what: &str) {
        println!("  [{}] {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.failures.push(what.to_owned());
        }
    }
}

fn run() -> Result<Vec<String>, String> {
    let ssid = wifi_name();
    let db_path: PathBuf =
        std::env::temp_dir().join(format!("hawkbyte-e2e-{}.db", std::process::id()));
    println!("network: {ssid}\ndb: temp file (WAL)");

    // 1. capture while a known download runs
    let cap = Capture::start("HawkbyteE2E", 262_144).map_err(|e| match e {
        EtwError::AccessDenied => "ACCESS_DENIED".to_owned(),
        other => format!("capture start failed: {other}"),
    })?;
    let mut child = Command::new("curl.exe")
        .args([
            "-s",
            "-o",
            "NUL",
            "-m",
            "60",
            &format!("https://speed.cloudflare.com/__down?bytes={BODY_BYTES}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start curl: {e}"))?;
    let curl_pid = child.id();

    let mut paths: HashMap<u32, Option<String>> = HashMap::new();
    let mut agg: Agg = HashMap::new();
    let mut finished_at: Option<Instant> = None;
    let hard_stop = Instant::now() + Duration::from_secs(75);
    loop {
        match cap.events().recv_timeout(Duration::from_millis(200)) {
            Ok(ev) => {
                // resolve while the process is still alive
                let path = paths
                    .entry(ev.pid)
                    .or_insert_with(|| process::image_path(ev.pid));
                if path.is_some() {
                    let proto = if ev.proto == Proto::Tcp { 6 } else { 17 };
                    let e = agg
                        .entry((ev.pid, ev.remote, proto, ev.remote_port, now()))
                        .or_default();
                    match ev.dir {
                        Direction::Send => e.0 += u64::from(ev.bytes),
                        Direction::Recv => e.1 += u64::from(ev.bytes),
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if finished_at.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
            finished_at = Some(Instant::now() + Duration::from_secs(4)); // drain trailing events (ETW flushes every 1 s)
        }
        if finished_at.is_some_and(|t| Instant::now() >= t) || Instant::now() >= hard_stop {
            break;
        }
    }
    let (parsed, dropped) = cap.counters();
    drop(cap);
    let _ = child.kill();
    println!(
        "capture: {parsed} events parsed, {dropped} dropped, {} distinct flow-seconds",
        agg.len()
    );

    // 2. build samples and store them
    let samples: Vec<FlowSample> = agg
        .iter()
        .filter_map(|((pid, ip, proto, port, ts), (tx, rx))| {
            let path = paths.get(pid)?.clone()?;
            Some(FlowSample {
                app_name: process::display_name(&path),
                app_path: path,
                remote_ip: *ip,
                proto: *proto,
                remote_port: *port,
                network_name: ssid.clone(),
                network_kind: "wifi".into(),
                tx: *tx,
                rx: *rx,
                ts: *ts,
            })
        })
        .collect();
    let curl_path = paths.get(&curl_pid).cloned().flatten();

    let mut store = Store::open(&db_path).map_err(|e| e.to_string())?;
    let stats = store.ingest(&samples, 0).map_err(|e| e.to_string())?;
    drop(store);
    println!(
        "ingested {} samples ({} loopback skipped)",
        stats.stored, stats.skipped_loopback
    );

    // 3. reopen read-only (what the UI thread would do) and query
    let ro = Store::open_readonly(&db_path).map_err(|e| e.to_string())?;
    let t = now();
    let range = Range::new(t - 600, t + 60).map_err(|e| e.to_string())?;
    let mut c = Check {
        failures: Vec::new(),
    };

    let apps = ro.usage_by_app(range, 50).map_err(|e| e.to_string())?;
    let curl = apps
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("curl.exe"));
    c.that(curl.is_some(), "app view lists curl.exe");
    let curl_rx = curl.map_or(0, |a| u64::try_from(a.rx).unwrap_or(0));
    println!("  curl rx = {curl_rx} B (payload {BODY_BYTES} B)");
    c.that(
        (BODY_BYTES..=BODY_BYTES + BODY_BYTES / 50).contains(&curl_rx),
        "curl rx is within 0..+2% of the 30,000,000 B payload (TLS overhead only)",
    );
    c.that(curl_path.is_some(), "curl pid resolved to an exe path");

    let nets = ro.usage_by_network(range).map_err(|e| e.to_string())?;
    let net = nets.iter().find(|n| n.name == ssid);
    c.that(net.is_some(), "wifi view lists the current network");
    c.that(
        net.is_some_and(|n| n.rx >= i64::try_from(BODY_BYTES).unwrap_or(i64::MAX)),
        "wifi total includes the download",
    );

    let sum_apps: i64 = apps.iter().map(|a| a.tx + a.rx).sum();
    let sum_nets: i64 = nets.iter().map(|n| n.tx + n.rx).sum();
    c.that(sum_apps == sum_nets, "app total equals wifi total");

    let matrix = ro
        .app_network_matrix(range, 100)
        .map_err(|e| e.to_string())?;
    c.that(
        matrix
            .iter()
            .any(|m| m.app_name.eq_ignore_ascii_case("curl.exe") && m.network_name == ssid),
        "app x wifi matrix has (curl.exe, current network)",
    );

    if let Some(a) = curl {
        let flows = ro
            .flows_for_app(a.app_id, range, 20, 0)
            .map_err(|e| e.to_string())?;
        c.that(!flows.is_empty(), "drilldown: curl has remote flows");
        let flow_rx: i64 = flows.iter().map(|f| f.rx).sum();
        c.that(
            flow_rx == a.rx,
            "drilldown: flow bytes add up to the app total",
        );
        if let Some(f) = flows.first() {
            let pts = ro
                .flow_samples(f.flow_id, range)
                .map_err(|e| e.to_string())?;
            c.that(!pts.is_empty(), "drilldown: per-minute samples exist");
            println!(
                "  top remote: {}:{} ({} B rx)",
                f.remote_ip, f.remote_port, f.rx
            );
        }
    }
    drop(ro);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", db_path.display()));
    }
    Ok(c.failures)
}

fn main() -> ExitCode {
    println!("Hawkbyte end-to-end capture test");
    match run() {
        Ok(f) if f.is_empty() => {
            println!("RESULT: PASS");
            ExitCode::SUCCESS
        }
        Ok(f) => {
            println!("RESULT: FAIL ({} check(s) failed)", f.len());
            ExitCode::from(1)
        }
        Err(e) if e == "ACCESS_DENIED" => {
            eprintln!("Not elevated: run from an Administrator terminal.");
            ExitCode::from(3)
        }
        Err(e) => {
            eprintln!("RESULT: ERROR {e}");
            ExitCode::from(2)
        }
    }
}
