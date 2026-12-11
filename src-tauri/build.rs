// Only the commands listed here are callable from the web view. Each one gets an
// `allow-<name>` permission that capabilities/main.json must grant explicitly.
const COMMANDS: &[&str] = &[
    "get_status",
    "get_live",
    "get_today",
    "list_networks",
    "usage_by_app",
    "usage_by_network",
    "app_network_matrix",
    "timeline",
    "flows_for_app",
    "flow_samples",
    "flow_spans",
    "get_settings",
    "set_start_with_windows",
    "get_budget",
    "set_budget",
    "start_capture",
    "stop_capture",
    "export_data",
];

fn main() {
    let attrs = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    if let Err(e) = tauri_build::try_build(attrs) {
        eprintln!("tauri build script failed: {e}");
        std::process::exit(1);
    }
}
