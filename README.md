# Hawkbyte

**See exactly which app used how much data, on which Wi-Fi.** A free, private network usage monitor for Windows 11, written in Rust.

Built for people on metered connections such as phone hotspots, where "why did I burn 14 GB today?" is a real question.

> **Status: early alpha.** The capture engine, database, tray app and drilldown UI are built and tested. The installer is not done yet, so there is no release to download. You can build and run it from source (below).

## What it does

- **Per-app bytes**: attributes traffic to the process that sent or received it (TCP and UDP/QUIC) using Windows' own ETW kernel network events.
- **App-wise, Wi-Fi-wise and app x Wi-Fi breakdowns**: which app used how much, how much each network used, and which app used which network.
- **Drilldown**: app, then remote host, then per-minute samples.
- **Live page**: current internet speed with a gliding live chart, the five apps using the most right now (reordering as it changes), today's total and your data cap. Pause any time.
- **History that persists**: local SQLite with hourly and daily rollups and configurable retention.
- **Resilient**: unsaved data is held and retried if the database is busy or the disk is full; a damaged history file is set aside (never deleted) and a fresh one started; every background wait is bounded so quitting cannot hang; a silent or crashed capture helper is detected and reported.
- **Private by design**: no telemetry, no accounts, no network calls of its own.

## How it works

| Piece | Role |
|---|---|
| `hawkbyte-core` | Pure Rust, no `unsafe`. SQLite store, rollups, queries, budgets, spike detection, offline geo lookup, export. |
| `hawkbyte-win` | The only crate with `unsafe` (each block documented). ETW capture, secure pipe, UAC launch, network info, autostart. |
| `hawkbyte-collector` | Small elevated helper. Streams per-second flow totals over a private pipe. Accepts no commands, writes no files. |
| `src-tauri` | The app: tray icon, lazily created window, command allowlist, background services. |
| `ui` | React interface: drilldown, Wi-Fi and app breakdowns, waterfall, data cap, settings. |

Without administrator rights Hawkbyte shows adapter totals per network and tracks your data cap. Full per-app capture asks for administrator permission once each time you start it, and runs only in the separate collector process.

**Start with Windows** is a per-user setting (no admin). At sign-in Hawkbyte starts in the tray with no window open, waits about 45 seconds, and samples gently, to stay light on memory and CPU.

## Known limitations

- **It measures this PC only.** On a phone hotspot, other devices using the hotspot and the phone's own apps count against your plan but are invisible to Hawkbyte. Your carrier's total will usually be higher than what Hawkbyte shows.
- **Payload bytes, not wire bytes.** Windows reports the data an app sent or received, not packet headers, retransmissions or Wi-Fi overhead, so totals read a little below the adapter's and well below the carrier's.
- **Per-app detail needs administrator approval each time you start capture** (Windows only exposes these events to administrators). Without it you still get adapter totals, speed, today's usage and the data cap.
- **Capture does not start by itself at sign-in**, because that would need a UAC prompt. Start it from Diagnostics when you want it.
- **Windows 11 only** for now. The installer is **not code-signed** (SmartScreen will warn) and there is **no auto-update**: download new versions yourself.
- **The web view costs memory while open** (roughly 250 MB, released when you close the window). Hawkbyte itself stays at a few MB in the tray.
- **Early alpha**: expect rough edges. Please report problems on the issue tracker.

## Install

Download `Hawkbyte_<version>_x64-setup.exe` from the releases page and run it. It installs for all users in `Program Files` (administrator approval needed once, so the elevated capture helper sits in a folder ordinary users cannot modify), adds a Start menu shortcut and an Add/Remove Programs entry, and shows the license. Uninstall from Settings > Apps; your history is kept unless you delete `%LOCALAPPDATA%\Hawkbyte`.

- **Windows 11** and the Microsoft Edge WebView2 Runtime (included with Windows 11) are required.
- **The installer is not code-signed yet**, so Windows SmartScreen may warn. Check the download against the SHA-256 published with the release: `Get-FileHash .\Hawkbyte_<version>_x64-setup.exe -Algorithm SHA256`.

## Command line

The installer adds a `hawkbyte` command. Open a new terminal after installing:

```powershell
hawkbyte help        # all commands
hawkbyte doctor      # check the installation and the history file
hawkbyte status      # today's use and the current network
hawkbyte top 7       # apps that used the most in the last 7 days
hawkbyte startup on  # start with Windows (off to stop)
hawkbyte update      # is there a newer version? (the only command that uses the network)
```

## Build and test

Requirements: Windows 11, Rust (version pinned in `rust-toolchain.toml`), Visual Studio Build Tools, Node.js.

```powershell
npm ci --prefix ui; npm run build --prefix ui   # once: the app embeds the built UI
cargo build --release -p hawkbyte-collector -p hawkbyte-cli   # once: the app's build script expects the bundled programs to exist
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm ci --prefix ui
npm run typecheck --prefix ui
node --test ui/tests
```

Build and run from source (the app looks for `hawkbyte-collector.exe` next to `hawkbyte.exe`):

```powershell
npm run build --prefix ui
cargo build --release -p hawkbyte-app -p hawkbyte-collector
.\target\release\hawkbyte.exe
```

Preview the interface in a browser with sample data (no Rust needed): `npm run preview --prefix ui`, then open `http://127.0.0.1:18780/`.

Build the installer and its checksum (the first run downloads NSIS, hash-checked by the Tauri bundler):

```powershell
.\scripts\package.ps1 -Repo https://github.com/<owner>/hawkbyte   # prints the release.json to publish
.\scripts\installer-test.ps1   # installs, verifies, runs, uninstalls (two UAC approvals); refuses to run if already installed
```

Test scripts (all use an isolated temporary data folder and stop only what they start):

```powershell
node scripts/e2e-app.mjs target/release/hawkbyte.exe      # drives the real window; one UAC approval; downloads 30 MB
node scripts/e2e-app.mjs target/release/hawkbyte.exe --skip-capture   # same without the UAC steps
.\scripts\soak.ps1            # opens/closes the window repeatedly; memory, handles and threads must return to baseline
.\scripts\recovery-test.ps1   # starts with a damaged database; it must be kept aside and a new one started
.\scripts\smoke.ps1           # idle memory and CPU of the tray-only app
.\scripts\e2e.ps1             # capture engine only (elevated PowerShell)
```

Idle cost, measured on the release build: tray-only about 4 MB private memory and 0% CPU. With the window open the web view adds roughly 250 MB, which is released when the window is closed.

## License

Hawkbyte is free software under the **GNU Affero General Public License v3.0 or later** (see [LICENSE](LICENSE)). You may use, study, change and share it. If you distribute it, or run a modified version as a network service, you must offer the complete source under the same license. It cannot be turned into closed software.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: see [SECURITY.md](SECURITY.md).

The name and logo are not covered by the license grant. Please do not present a modified build as the official Hawkbyte.

## Author

Built by **Rajesh Kumar G**: [rajeshkumarg.com](https://rajeshkumarg.com) · [github.com/Rajeshkumarg-14](https://github.com/Rajeshkumarg-14)
