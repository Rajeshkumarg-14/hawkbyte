//! The only functions the web view can call. Every argument struct rejects unknown fields and
//! every value is validated here again (the UI's checks are convenience, not security).

use std::io::Write;
use std::path::PathBuf;

use hawkbyte_core::budget::Budget;
use hawkbyte_core::db::Store;
use hawkbyte_core::error::CoreError;
use hawkbyte_core::export;
use hawkbyte_core::model::{
    AppNetworkUsage, AppUsage, Bucket, FlowRow, NetworkInfo, NetworkUsage, Range, SpanRow,
    TimelinePoint,
};
use hawkbyte_win::registry;
use serde::Deserialize;
use tauri::State;

use hawkbyte_core::timeutil::{day_start_ts, local_day};

use crate::capture;
use crate::live::{self, LiveApp, SpeedPoint};
use crate::state::{lock, AppState, CaptureState, NetInfo, StatusView, AUTOSTART_NAME};
use crate::view::{self, BudgetView, SettingsView};

type St<'a> = State<'a, AppState>;
type Res<T> = Result<T, String>;

fn msg(e: CoreError) -> String {
    e.to_string()
}

fn ro(st: &AppState) -> Res<Store> {
    Store::open_readonly(&st.db_path).map_err(msg)
}

fn valid(r: Range) -> Res<Range> {
    Range::new(r.from, r.to).map_err(msg)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageArgs {
    range: Range,
    network_id: Option<i64>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeArgs {
    range: Range,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatrixArgs {
    range: Range,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineArgs {
    range: Range,
    bucket: Bucket,
    app_id: Option<i64>,
    network_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowsArgs {
    app_id: i64,
    range: Range,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SamplesArgs {
    flow_id: i64,
    range: Range,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpansArgs {
    range: Range,
    app_id: Option<i64>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartupArgs {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetArgs {
    budget: Option<Budget>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum ExportKind {
    Csv,
    Json,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportArgs {
    kind: ExportKind,
    range: Range,
}

#[tauri::command]
pub async fn get_status(state: St<'_>) -> Res<StatusView> {
    Ok(state.status_view())
}

/// What the Live page shows: current speed, a short history, and the busiest apps right now.
#[derive(serde::Serialize)]
pub struct LiveView {
    rx: f64,
    tx: f64,
    history: Vec<SpeedPoint>,
    top: Vec<LiveApp>,
    capture: CaptureState,
    network: Option<NetInfo>,
    window_secs: i64,
}

#[tauri::command]
pub async fn get_live(state: St<'_>) -> Res<LiveView> {
    let snap = lock(&state.shared.live).snapshot(now(), 5);
    let (capture, network) = {
        let st = lock(&state.shared.status);
        (st.capture, st.network.clone())
    };
    Ok(LiveView {
        rx: snap.rx,
        tx: snap.tx,
        history: snap.history,
        top: snap.top,
        capture,
        network,
        window_secs: live::WINDOW_SECS,
    })
}

#[derive(serde::Serialize)]
pub struct TodayView {
    tx: i64,
    rx: i64,
    /// Local midnight, unix seconds.
    since: i64,
}

/// Start of the local day containing `now`.
fn today_start(now: i64, tz_offset: i64) -> i64 {
    day_start_ts(local_day(now, tz_offset), tz_offset)
}

#[tauri::command]
pub async fn get_today(state: St<'_>) -> Res<TodayView> {
    let n = now();
    let since = today_start(n, state.tz_offset);
    let (tx, rx) = ro(&state)?
        .iface_total(Range::new(since, n + 60).map_err(msg)?)
        .map_err(msg)?;
    Ok(TodayView { tx, rx, since })
}

#[tauri::command]
pub async fn list_networks(state: St<'_>) -> Res<Vec<NetworkInfo>> {
    ro(&state)?.networks().map_err(msg)
}

#[tauri::command]
pub async fn usage_by_app(state: St<'_>, args: UsageArgs) -> Res<Vec<AppUsage>> {
    let r = valid(args.range)?;
    ro(&state)?
        .usage_by_app_on(r, args.network_id, args.limit.unwrap_or(200))
        .map_err(msg)
}

#[tauri::command]
pub async fn usage_by_network(state: St<'_>, args: RangeArgs) -> Res<Vec<NetworkUsage>> {
    ro(&state)?
        .usage_by_network(valid(args.range)?)
        .map_err(msg)
}

#[tauri::command]
pub async fn app_network_matrix(state: St<'_>, args: MatrixArgs) -> Res<Vec<AppNetworkUsage>> {
    ro(&state)?
        .app_network_matrix(valid(args.range)?, args.limit.unwrap_or(500))
        .map_err(msg)
}

#[tauri::command]
pub async fn timeline(state: St<'_>, args: TimelineArgs) -> Res<Vec<TimelinePoint>> {
    let r = valid(args.range)?;
    ro(&state)?
        .timeline_on(
            r,
            args.bucket,
            args.app_id,
            args.network_id,
            state.tz_offset,
        )
        .map_err(msg)
}

#[tauri::command]
pub async fn flows_for_app(state: St<'_>, args: FlowsArgs) -> Res<Vec<FlowRow>> {
    let r = valid(args.range)?;
    let mut rows = ro(&state)?
        .flows_for_app(
            args.app_id,
            r,
            args.limit.unwrap_or(1000),
            args.offset.unwrap_or(0),
        )
        .map_err(msg)?;
    for row in &mut rows {
        if let Some(g) = row
            .remote_ip
            .parse()
            .ok()
            .and_then(|ip| state.geo.lookup(&ip))
        {
            row.asn = Some(i64::from(g.asn));
            row.country = Some(g.country.clone());
            row.org = Some(g.org.clone());
        }
    }
    Ok(rows)
}

#[tauri::command]
pub async fn flow_samples(state: St<'_>, args: SamplesArgs) -> Res<Vec<TimelinePoint>> {
    ro(&state)?
        .flow_samples(args.flow_id, valid(args.range)?)
        .map_err(msg)
}

#[tauri::command]
pub async fn flow_spans(state: St<'_>, args: SpansArgs) -> Res<Vec<SpanRow>> {
    ro(&state)?
        .flow_spans(valid(args.range)?, args.app_id, args.limit.unwrap_or(2000))
        .map_err(msg)
}

fn settings(st: &AppState) -> Res<SettingsView> {
    let entry = registry::autostart_command(AUTOSTART_NAME)
        .map_err(|e| e.to_string())?
        .is_some();
    let approved = registry::approved_by_user(AUTOSTART_NAME).map_err(|e| e.to_string())?;
    Ok(view::settings_view(entry, approved, st.geo.len()))
}

#[tauri::command]
pub async fn get_settings(state: St<'_>) -> Res<SettingsView> {
    settings(&state)
}

#[tauri::command]
pub async fn set_start_with_windows(state: St<'_>, args: StartupArgs) -> Res<SettingsView> {
    if args.enabled {
        let cmd = format!("\"{}\" --startup", state.exe.display());
        registry::set_autostart(AUTOSTART_NAME, &cmd).map_err(|e| e.to_string())?;
    } else {
        registry::remove_autostart(AUTOSTART_NAME).map_err(|e| e.to_string())?;
    }
    settings(&state)
}

fn load_budget(st: &AppState) -> Res<Option<Budget>> {
    let raw = ro(st)?.get_setting("budget").map_err(msg)?;
    Ok(raw.and_then(|s| serde_json::from_str::<Budget>(&s).ok()))
}

fn budget_state(st: &AppState) -> Res<BudgetView> {
    let b = load_budget(st)?;
    let store = ro(st)?;
    view::budget_view(b, now(), st.tz_offset, |s, e| {
        Range::new(s, e).and_then(|r| store.iface_total(r))
    })
    .map_err(msg)
}

#[tauri::command]
pub async fn get_budget(state: St<'_>) -> Res<BudgetView> {
    budget_state(&state)
}

#[tauri::command]
pub async fn set_budget(state: St<'_>, args: BudgetArgs) -> Res<BudgetView> {
    let store = Store::open(&state.db_path).map_err(msg)?;
    match args.budget {
        Some(b) => {
            let b = Budget::new(b.cap_bytes, b.period, b.reset_day).map_err(msg)?;
            let json =
                serde_json::to_string(&b).map_err(|_| "Could not save the cap.".to_owned())?;
            store.set_setting("budget", &json).map_err(msg)?;
        }
        None => store.set_setting("budget", "null").map_err(msg)?,
    }
    drop(store);
    budget_state(&state)
}

#[tauri::command]
pub async fn start_capture(window: tauri::WebviewWindow, state: St<'_>) -> Res<StatusView> {
    let owner = window.hwnd().ok().map(|h| h.0 as isize);
    capture::start(&state, owner)?;
    Ok(state.status_view())
}

#[tauri::command]
pub async fn stop_capture(state: St<'_>) -> Res<StatusView> {
    capture::stop(&state);
    Ok(state.status_view())
}

fn downloads_dir() -> Res<PathBuf> {
    let home = std::env::var_os("USERPROFILE").ok_or("Could not find your user folder.")?;
    Ok(PathBuf::from(home).join("Downloads"))
}

#[tauri::command]
pub async fn export_data(state: St<'_>, args: ExportArgs) -> Res<String> {
    let r = valid(args.range)?;
    let rows = ro(&state)?.app_network_matrix(r, 5000).map_err(msg)?;
    let (ext, body) = match args.kind {
        ExportKind::Csv => ("csv", export::matrix_csv(&rows)),
        ExportKind::Json => ("json", export::to_json(&rows).map_err(msg)?),
    };
    // The file name and folder are chosen here; nothing path-like comes from the web view.
    let dir = downloads_dir()?;
    std::fs::create_dir_all(&dir)
        .map_err(|_| "Could not open your Downloads folder.".to_owned())?;
    let name = export::file_name(now(), ext).map_err(msg)?;
    let path = dir.join(name);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true) // never overwrite an existing file
        .open(&path)
        .map_err(|_| "Could not create the export file (does it already exist?).".to_owned())?;
    f.write_all(body.as_bytes())
        .map_err(|_| "Could not write the export file.".to_owned())?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse<T: for<'de> Deserialize<'de>>(j: &str) -> Result<T, serde_json::Error> {
        serde_json::from_str(j)
    }

    #[test]
    fn arguments_reject_unknown_fields() {
        assert!(
            parse::<UsageArgs>(r#"{"range":{"from":1,"to":2},"network_id":null,"limit":5}"#)
                .is_ok()
        );
        assert!(parse::<UsageArgs>(r#"{"range":{"from":1,"to":2},"evil":1}"#).is_err());
        assert!(parse::<StartupArgs>(r#"{"enabled":true,"x":1}"#).is_err());
        assert!(
            parse::<ExportArgs>(r#"{"kind":"csv","range":{"from":1,"to":2},"path":"C:/x"}"#)
                .is_err()
        );
        assert!(parse::<TimelineArgs>(r#"{"range":{"from":1,"to":2},"bucket":"week"}"#).is_err());
    }

    #[test]
    fn today_starts_at_local_midnight() {
        use hawkbyte_core::timeutil::days_from_civil;
        let ist = 19_800;
        // 2026-12-10 20:00 UTC is 01:30 on 11 Dec in India: today began at 11 Dec 00:00 IST.
        let now = days_from_civil(2026, 12, 10) * 86_400 + 20 * 3600;
        assert_eq!(
            today_start(now, ist),
            days_from_civil(2026, 12, 11) * 86_400 - ist
        );
        assert_eq!(today_start(now, 0), days_from_civil(2026, 12, 10) * 86_400);
        let midnight = today_start(now, ist);
        assert_eq!(
            today_start(midnight, ist),
            midnight,
            "midnight belongs to the new day"
        );
        assert_eq!(today_start(midnight - 1, ist), midnight - 86_400);
    }

    #[test]
    fn export_kind_only_accepts_known_values() {
        assert!(parse::<ExportArgs>(r#"{"kind":"csv","range":{"from":1,"to":2}}"#).is_ok());
        assert!(parse::<ExportArgs>(r#"{"kind":"exe","range":{"from":1,"to":2}}"#).is_err());
    }

    #[test]
    fn ranges_are_revalidated_even_though_they_deserialise() {
        let a: UsageArgs = parse(r#"{"range":{"from":50,"to":10}}"#).unwrap();
        assert!(valid(a.range).is_err());
        let huge: UsageArgs = parse(r#"{"range":{"from":0,"to":999999999999}}"#).unwrap();
        assert!(valid(huge.range).is_err());
        let ok: UsageArgs = parse(r#"{"range":{"from":0,"to":3600}}"#).unwrap();
        assert!(valid(ok.range).is_ok());
    }

    #[test]
    fn budget_args_accept_null_to_clear() {
        let a: BudgetArgs = parse(r#"{"budget":null}"#).unwrap();
        assert!(a.budget.is_none());
        let b: BudgetArgs =
            parse(r#"{"budget":{"cap_bytes":5,"period":"month","reset_day":1}}"#).unwrap();
        assert!(b.budget.is_some());
        assert!(
            parse::<BudgetArgs>(r#"{"budget":{"cap_bytes":5,"period":"year","reset_day":1}}"#)
                .is_err()
        );
    }

    #[test]
    fn core_error_messages_contain_no_user_data() {
        assert_eq!(
            msg(CoreError::Invalid("range start must be before end")),
            "invalid argument: range start must be before end"
        );
    }
}
