# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/),
and the project uses [Semantic Versioning](https://semver.org/) (0.x versions may change freely).

## [0.2.0] - 2026-12-15 (early alpha)

### Added
- A `hawkbyte` terminal command (added to `PATH` by the installer): `help`, `version`, `doctor`, `status`, `top`, `startup`, `update` and `open`.
  `update` only reports a newer version and its checksum; it downloads and installs nothing.

### Changed
- New look: sliding navigation highlight, gradient live chart, gliding numbers, ring gauge for the data cap,
  floating dock on narrow windows; the dark theme is true black.
- "Using the most right now" fills its card when there is nothing to list.

## [0.1.0] - 2026-12-15 (early alpha)

First public version.

### Added
- **Per-app network usage** for TCP and UDP/QUIC, read from Windows' own kernel network events (ETW).
- **Breakdowns**: by app, by Wi-Fi, and app x Wi-Fi, with drilldown from app to remote host to per-minute samples, and a connection waterfall.
- **Live page**: current download and upload speed with a live chart, the five apps using the most right now, today's total and your data cap. Pause any time.
- **Data cap** per day, week or month with a billing reset day, tracked from adapter totals (works without admin rights).
- **Local history** in SQLite with hourly and daily rollups, retention (14 days minute detail, 90 days hourly, daily kept) and CSV/JSON export.
- **Optional offline owner lookup** of remote addresses from an `ip2asn` file you provide. Hawkbyte never downloads it.
- **Start with Windows** (per user, no admin): starts hidden in the tray, waits about 45 seconds, then samples gently.
- **Windows installer** (per machine, NSIS) with the elevated capture helper next to the app, a license page, Start menu shortcut and a clean uninstall.
- Dark and light themes, phone-width layout with a bottom dock, keyboard navigation and a reduced-motion mode.

### Security and privacy
- No telemetry, accounts or network calls of its own (from 0.2.0, the `update` command contacts the website when you run it); the web view only loads its own files under a strict content security policy.
- Full capture runs in a separate elevated helper that accepts no commands and writes no files, talking to the app over a random-named private pipe whose client is verified.
- The window can call only a fixed list of commands, each with strict argument validation.

### Resilience
- Unsaved data is held and retried when the database is busy or the disk is full; a damaged history file is set aside intact and a new one started; stopping or quitting cannot hang on a silent helper; a crashed or silent capture helper is detected and reported.

### Known limitations
See the README and the website.
