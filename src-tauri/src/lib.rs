//! Hawkbyte desktop app: a tray icon that owns the background services, and a window that is
//! created only when opened (so a tray-only Hawkbyte does not keep a web view in memory).

mod args;
mod capture;
mod commands;
mod lines;
mod live;
mod recovery;
mod sampler;
mod state;
mod view;
mod writer;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hawkbyte_core::iprange::GeoDb;
use hawkbyte_win::{dialog, net, signal, single_instance, tz, WinError};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::state::{join_timeout, lock, AppState, Shared, WriterMsg};

const INSTANCE_NAME: &str = "HawkbyteApp";
/// A second launch signals this so the running copy shows its window.
const SHOW_SIGNAL: &str = "HawkbyteShow";
/// How long shutdown waits for each background thread before giving up on it.
const THREAD_JOIN_LIMIT: Duration = Duration::from_secs(2);

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

/// Startup problems happen before any window exists and the release app has no console, so they
/// are shown in a native box. Nothing else would tell the user why Hawkbyte did not appear.
fn fatal(text: &str) -> ! {
    dialog::show_error("Hawkbyte could not start", text);
    std::process::exit(1);
}

fn data_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let dir = PathBuf::from(base).join("Hawkbyte");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the data folder ({})", e.kind()))?;
    Ok(dir)
}

fn init_state(startup: bool) -> Result<AppState, String> {
    let dir = data_dir()?;
    let db_path = dir.join("hawkbyte.db");
    let opened = recovery::open_or_recover(&db_path, unix_now())?;
    let shared = Arc::new(Shared::new());
    *lock(&shared.notice) = opened.notice;
    let tz_offset = tz::local_offset_secs();
    let (tx, rx) = sync_channel(4096);

    let writer = writer::spawn(
        opened.store,
        rx,
        Arc::clone(&shared),
        tz_offset,
        Some(db_path.clone()),
    )
    .map_err(|e| e.to_string())?;
    let sampler =
        sampler::spawn(Arc::clone(&shared), tx.clone(), startup).map_err(|e| e.to_string())?;
    // Optional offline owner lookup: only a file the user placed here, never downloaded.
    let geo = GeoDb::load(&dir.join("geo").join("ip2asn-combined.tsv"))
        .map(|(g, _)| g)
        .unwrap_or_default();

    // Seed the status once so the first screen already knows the network.
    if let Some(n) = net::active_network() {
        lock(&shared.status).network = Some(state::NetInfo {
            name: n.name,
            kind: n.kind.to_owned(),
            metered: n.metered,
        });
    }
    Ok(AppState {
        db_path,
        exe: std::env::current_exe().map_err(|e| e.to_string())?,
        tz_offset,
        writer: tx,
        shared,
        capture: Mutex::new(None),
        geo,
        threads: Mutex::new(vec![writer, sampler]),
    })
}

fn open_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Hawkbyte")
        .inner_size(1100.0, 760.0)
        .min_inner_size(360.0, 480.0)
        .build();
    match built {
        Ok(_) => {
            let st = app.state::<AppState>();
            st.shared.window_open.store(true, Ordering::Relaxed);
            st.shared.wake_all(); // refresh the network and sample quickly now that someone is looking
        }
        Err(_) => dialog::show_error(
            "Hawkbyte could not open its window",
            "Hawkbyte needs the Microsoft Edge WebView2 Runtime, which is part of Windows 11 and \
             Microsoft Edge. Please install or repair it, then open Hawkbyte again.\n\n\
             Hawkbyte keeps tracking your usage in the system tray in the meantime.",
        ),
    }
}

/// Deliver the shutdown message even if the queue is momentarily full, but never wait forever.
fn send_shutdown(tx: &SyncSender<WriterMsg>) {
    let end = Instant::now() + THREAD_JOIN_LIMIT;
    loop {
        match tx.try_send(WriterMsg::Shutdown) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => return,
            Err(TrySendError::Full(_)) => {
                if Instant::now() >= end {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Stop everything. Every wait is bounded, so a stuck thread can delay quitting by a couple of
/// seconds but can never prevent it. Safe to call twice.
fn shutdown(app: &AppHandle) {
    let st = app.state::<AppState>();
    st.shared.quit.store(true, Ordering::Relaxed);
    st.shared.wake_all();
    let _ = signal::notify(SHOW_SIGNAL); // wakes the show-window listener so it can exit
    capture::stop(&st);
    send_shutdown(&st.writer);
    let threads: Vec<_> = lock(&st.threads).drain(..).collect();
    for t in threads {
        let _ = join_timeout(t, THREAD_JOIN_LIMIT);
    }
}

/// Opens the window when another launch asks for it. Waits on a kernel event, so it costs nothing
/// while idle (one timer wake-up every 30 s at most).
fn spawn_show_listener(app: &AppHandle, listener: signal::Listener) {
    let handle = app.clone();
    let thread = std::thread::Builder::new()
        .name("hawkbyte-show".into())
        .spawn(move || loop {
            let asked = listener.wait(30_000);
            if handle
                .state::<AppState>()
                .shared
                .quit
                .load(Ordering::Relaxed)
            {
                return;
            }
            if asked {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || open_window(&h));
            }
        });
    if let Ok(t) = thread {
        lock(&app.state::<AppState>().threads).push(t);
    }
}

fn build_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let open = MenuItem::with_id(app, "open", "Open Hawkbyte", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::new()
        .icon(Image::from_bytes(include_bytes!("../icons/32x32.png"))?)
        .tooltip("Hawkbyte")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => open_window(app),
            "quit" => {
                shutdown(app);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn run() {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(m) => fatal(&m),
    };
    let _instance = match single_instance::acquire(INSTANCE_NAME) {
        Ok(g) => g,
        Err(WinError::AlreadyRunning) => {
            // Already in the tray: a manual launch brings its window forward. A launch at
            // sign-in (--startup) stays silent.
            if !args.startup {
                let _ = signal::notify(SHOW_SIGNAL);
            }
            return;
        }
        Err(e) => fatal(&e.to_string()),
    };
    let listener = signal::Listener::create(SHOW_SIGNAL).ok();
    let state = match init_state(args.startup) {
        Ok(s) => s,
        Err(m) => fatal(&m),
    };

    let startup = args.startup;
    let mut listener = listener;
    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::get_live,
            commands::get_today,
            commands::list_networks,
            commands::usage_by_app,
            commands::usage_by_network,
            commands::app_network_matrix,
            commands::timeline,
            commands::flows_for_app,
            commands::flow_samples,
            commands::flow_spans,
            commands::get_settings,
            commands::set_start_with_windows,
            commands::get_budget,
            commands::set_budget,
            commands::start_capture,
            commands::stop_capture,
            commands::export_data,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                window
                    .app_handle()
                    .state::<AppState>()
                    .shared
                    .window_open
                    .store(false, Ordering::Relaxed);
            }
        })
        .setup(move |app| {
            build_tray(app)?;
            if let Some(l) = listener.take() {
                spawn_show_listener(app.handle(), l);
            }
            if !startup {
                open_window(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(a) => a,
        Err(e) => fatal(&format!("Hawkbyte could not start its window system: {e}")),
    };
    app.run(|handle, event| match event {
        // Closing the window must not quit: Hawkbyte keeps tracking from the tray.
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        RunEvent::Exit => shutdown(handle),
        _ => {}
    });
}
