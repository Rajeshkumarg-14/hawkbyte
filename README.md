# Hawkbyte

**See exactly which app used how much data, on which Wi-Fi.** A free, private network usage monitor for Windows 11, written in Rust.

Built for people on metered connections such as phone hotspots, where "why did I burn 14 GB today?" is a real question.

> **Status: early alpha.** The capture engine, database, tray app and drilldown UI are built and tested. The installer is not done yet, so there is no release to download. You can build and run it from source (below).

## What it does

- **Per-app bytes**: attributes traffic to the process that sent or received it (TCP and UDP/QUIC) using Windows' own ETW kernel network events.
- **App-wise, Wi-Fi-wise and app x Wi-Fi breakdowns**: which app used how much, how much each network used, and which app used which network.
- **Drilldown**: app, then remote host, then per-minute samples.
- **History that persists**: local SQLite with hourly and daily rollups and configurable retention.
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

## Build and test

Requirements: Windows 11, Rust (version pinned in `rust-toolchain.toml`), Visual Studio Build Tools, Node.js.

```powershell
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

End-to-end test (needs an elevated PowerShell; downloads 30 MB and checks it through every layer):

```powershell
.\scripts\e2e.ps1
```

## License

Hawkbyte is free software under the **GNU Affero General Public License v3.0 or later** (see [LICENSE](LICENSE)). You may use, study, change and share it. If you distribute it, or run a modified version as a network service, you must offer the complete source under the same license. It cannot be turned into closed software.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: see [SECURITY.md](SECURITY.md).

The name and logo are not covered by the license grant. Please do not present a modified build as the official Hawkbyte.
