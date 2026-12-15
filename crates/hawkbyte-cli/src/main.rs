//! `hawkbyte` (hawkbyte-cli.exe): command-line helpers. Reads the same local history as the app, never writes to it.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use hawkbyte_cli::{format_bytes, parse, parse_release, parse_version, Command, CREDIT, HELP};
use hawkbyte_core::db::Store;
use hawkbyte_core::model::Range;
use hawkbyte_core::timeutil::{day_start_ts, local_day};
use hawkbyte_win::{net, registry, single_instance, tz, WinError};

const AUTOSTART_NAME: &str = "Hawkbyte";
const INSTANCE_NAME: &str = "HawkbyteApp";
const RELEASE_INFO: &str = "https://rajeshkumarg-14.github.io/hawkbyte/release.json";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `println!` panics when output is closed early (for example piped into `Select -First 1`).
macro_rules! say {
    ($($t:tt)*) => { let _ = writeln!(std::io::stdout(), $($t)*); };
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match parse(&args) {
        Ok(command) => run(command),
        Err(message) => Err(format!("{message}\nRun `hawkbyte help` for the commands.")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            let _ = writeln!(std::io::stderr(), "error: {message}");
            ExitCode::from(2)
        }
    }
}

/// `Ok(false)` means the command ran and found a problem.
fn run(command: Command) -> Result<bool, String> {
    match command {
        Command::Help => {
            say!("{HELP}");
        }
        Command::Version => {
            say!("hawkbyte {VERSION}\n{CREDIT}");
        }
        Command::Doctor => return Ok(doctor()),
        Command::Status => status()?,
        Command::Top(days) => top(days)?,
        Command::Startup(change) => startup(change)?,
        Command::Update => update()?,
        Command::Open => {
            std::process::Command::new(app_exe()?)
                .spawn()
                .map_err(|e| format!("could not start Hawkbyte ({})", e.kind()))?;
        }
    }
    Ok(true)
}

/// A program installed next to this one.
fn sibling(name: &str) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = me.parent().ok_or("cannot find the install folder")?;
    Ok(dir.join(name))
}

fn app_exe() -> Result<PathBuf, String> {
    let exe = sibling("hawkbyte.exe")?;
    if exe.is_file() {
        Ok(exe)
    } else {
        Err("hawkbyte.exe is not next to this tool; reinstall Hawkbyte".to_owned())
    }
}

fn database() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("Hawkbyte").join("hawkbyte.db"))
}

fn history() -> Result<Store, String> {
    let path = database()?;
    if !path.is_file() {
        return Err("no history yet: open Hawkbyte once so it can start recording".to_owned());
    }
    Store::open_readonly(&path).map_err(|e| format!("cannot read the history ({e})"))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// From local midnight `days - 1` days ago until now.
fn last_days(days: u32) -> Result<Range, String> {
    let offset = tz::local_offset_secs();
    let now = now();
    let first = local_day(now, offset) - i64::from(days - 1);
    Range::new(day_start_ts(first, offset), now + 60).map_err(|e| e.to_string())
}

fn status() -> Result<(), String> {
    let (tx, rx) = history()?
        .iface_total(last_days(1)?)
        .map_err(|e| e.to_string())?;
    match net::active_network() {
        Some(n) => {
            let metered = if n.metered { ", metered" } else { "" };
            say!("Network : {} ({}{metered})", n.name, n.kind);
        }
        None => {
            say!("Network : offline");
        }
    }
    say!(
        "Today   : {} (received {}, sent {})",
        format_bytes(tx + rx),
        format_bytes(rx),
        format_bytes(tx)
    );
    say!(
        "App     : {}",
        if app_running() {
            "running"
        } else {
            "not running (nothing new is recorded)"
        }
    );
    Ok(())
}

fn top(days: u32) -> Result<(), String> {
    let apps = history()?
        .usage_by_app(last_days(days)?, 15)
        .map_err(|e| e.to_string())?;
    if apps.is_empty() {
        say!("No per-app data for this period. Start full capture in the app to record it.");
        return Ok(());
    }
    say!(
        "{:<32} {:>12} {:>12} {:>12}",
        "APP",
        "TOTAL",
        "RECEIVED",
        "SENT"
    );
    for a in apps {
        let name: String = a.name.chars().take(32).collect();
        say!(
            "{name:<32} {:>12} {:>12} {:>12}",
            format_bytes(a.rx + a.tx),
            format_bytes(a.rx),
            format_bytes(a.tx)
        );
    }
    Ok(())
}

fn startup(change: Option<bool>) -> Result<(), String> {
    match change {
        Some(true) => {
            let command = format!("\"{}\" --startup", app_exe()?.display());
            registry::set_autostart(AUTOSTART_NAME, &command).map_err(|e| e.to_string())?;
        }
        Some(false) => {
            registry::remove_autostart(AUTOSTART_NAME).map_err(|e| e.to_string())?;
        }
        None => {}
    }
    let entry = registry::autostart_command(AUTOSTART_NAME)
        .map_err(|e| e.to_string())?
        .is_some();
    let allowed = registry::approved_by_user(AUTOSTART_NAME).map_err(|e| e.to_string())?;
    let state = match (entry, allowed) {
        (false, _) => "off",
        (true, true) => "on",
        (true, false) => "off (disabled in Task Manager's Startup apps)",
    };
    say!("Start with Windows: {state}");
    Ok(())
}

fn app_running() -> bool {
    matches!(
        single_instance::acquire(INSTANCE_NAME),
        Err(WinError::AlreadyRunning)
    )
}

/// The WebView2 runtime installs a numbered folder here.
fn webview2_present() -> bool {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join(r"Microsoft\EdgeWebView\Application"))
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(|c: char| c.is_ascii_digit())
                && e.path().join("msedgewebview2.exe").is_file()
        })
}

fn database_check() -> Result<String, String> {
    let store = history()?;
    let schema = store.schema_version().map_err(|e| e.to_string())?;
    let verdict: String = store
        .connection()
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if verdict == "ok" {
        Ok(format!("healthy, schema {schema}"))
    } else {
        Err(
            "the history file is damaged; Hawkbyte sets it aside and starts a new one when opened"
                .to_owned(),
        )
    }
}

fn doctor() -> bool {
    let mut healthy = true;
    let mut line = |ok: bool, what: &str, note: &str| {
        healthy &= ok;
        say!("[{}] {what}: {note}", if ok { " OK " } else { "FAIL" });
    };
    say!("Hawkbyte {VERSION}");
    let app = app_exe();
    line(
        app.is_ok(),
        "App",
        app.as_ref().map_or_else(String::as_str, |_| "installed"),
    );
    let collector = sibling("hawkbyte-collector.exe").is_ok_and(|p| p.is_file());
    line(
        collector,
        "Capture helper",
        if collector {
            "installed"
        } else {
            "missing; reinstall Hawkbyte"
        },
    );
    let webview = webview2_present();
    line(
        webview,
        "WebView2 runtime",
        if webview {
            "installed"
        } else {
            "missing; install Microsoft Edge WebView2"
        },
    );
    match database_check() {
        Ok(note) => line(true, "History", &note),
        Err(note) => line(false, "History", &note),
    }
    match net::active_network() {
        Some(n) => line(true, "Network", &format!("{} ({})", n.name, n.kind)),
        None => line(true, "Network", "offline"),
    }
    let auto = registry::autostart_effective(AUTOSTART_NAME);
    line(
        auto.is_ok(),
        "Start with Windows",
        match auto {
            Ok(true) => "on",
            Ok(false) => "off",
            Err(_) => "could not be read",
        },
    );
    line(
        true,
        "App running",
        if app_running() { "yes" } else { "no" },
    );
    healthy
}

/// Ask the website which version is current, using the `curl.exe` that ships with Windows.
fn update() -> Result<(), String> {
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let curl = PathBuf::from(root).join(r"System32\curl.exe");
    let output = std::process::Command::new(curl)
        .args([
            "--fail",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "20",
            "--max-filesize",
            "65536",
            RELEASE_INFO,
        ])
        .output()
        .map_err(|e| format!("could not run curl ({})", e.kind()))?;
    if !output.status.success() {
        return Err("could not reach the Hawkbyte website; check your connection".to_owned());
    }
    let release = parse_release(&String::from_utf8_lossy(&output.stdout))?;
    if parse_version(&release.version) <= parse_version(VERSION) {
        say!("You have the latest version ({VERSION}).");
    } else {
        say!(
            "Version {} is available (you have {VERSION}).",
            release.version
        );
        say!("Download : {}", release.url);
        say!("SHA-256  : {}", release.sha256);
        say!(
            "Nothing was downloaded. Check the SHA-256 after downloading, then run the installer."
        );
    }
    Ok(())
}
