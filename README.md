# Hawkbyte

**See exactly which app used how much data, on which Wi-Fi.** A free, private network usage monitor for Windows 11, written in Rust.

Built for people on metered connections such as phone hotspots, where "why did I burn 14 GB today?" is a real question.

> **Status: early alpha.** The capture engine, database and queries are built and tested end to end. The desktop app (tray, drilldown UI, installer) is in progress. There is no release to download yet.

## What it does

- **Per-app bytes**: attributes traffic to the process that sent or received it (TCP and UDP/QUIC) using Windows' own ETW kernel network events.
- **App-wise, Wi-Fi-wise and app x Wi-Fi breakdowns**: which app used how much, how much each network used, and which app used which network.
- **Drilldown**: app, then remote host, then per-minute samples.
- **History that persists**: local SQLite with hourly and daily rollups and configurable retention.
- **Private by design**: no telemetry, no accounts, no network calls of its own.

## How it works

| Piece | Role |
|---|---|
| `hawkbyte-core` | Pure Rust, no `unsafe`. SQLite store, write-time rollups, queries, retention. |
| `hawkbyte-win` | The only crate with `unsafe` (each block documented). ETW capture and process lookup. |

Full per-app capture needs Administrator rights (ETW). Without admin the app is limited to adapter totals and the connection list.

## Build and test

Requirements: Windows 11, Rust (version pinned in `rust-toolchain.toml`), Visual Studio Build Tools.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

End-to-end test (needs an elevated PowerShell; downloads 30 MB and checks it through every layer):

```powershell
.\scripts\e2e.ps1
```

## License

Hawkbyte is free software under the **GNU Affero General Public License v3.0 or later** (see [LICENSE](LICENSE)). You may use, study, change and share it. If you distribute it, or run a modified version as a network service, you must offer the complete source under the same license. It cannot be turned into closed software.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: see [SECURITY.md](SECURITY.md).

The name and logo are not covered by the license grant. Please do not present a modified build as the official Hawkbyte.
