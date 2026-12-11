# Security

## Reporting a vulnerability

Please report security issues privately using GitHub's "Report a vulnerability" (private security advisory) on this repository. Do not open a public issue for a vulnerability. Expect an acknowledgement within a few days.

## Design notes

- Hawkbyte makes no network connections of its own and sends no telemetry.
- Full per-app capture runs in a separate, elevated collector process that accepts no commands and writes no files. The main app runs without administrator rights.
- All `unsafe` code is confined to the `hawkbyte-win` crate and documented block by block.
- Releases are published with SHA-256 checksums. There is no auto-update.
