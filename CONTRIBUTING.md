# Contributing to Hawkbyte

Thanks for helping. Hawkbyte is free software (AGPL-3.0-or-later). By submitting a contribution you agree it is licensed under the same terms.

## Ground rules

- **Privacy first.** No telemetry, no hidden network calls, no logging of IP addresses, file names or URLs. Error messages carry codes and counts only.
- **No `unsafe` outside `hawkbyte-win`**, and every `unsafe` block there needs a `// SAFETY:` comment.
- **No `unwrap`, `expect` or `panic!` outside tests.** Use typed errors (`thiserror`).
- **Validate at boundaries.** Anything from the UI, a file or the OS is untrusted.
- **New dependencies need justification**: what it does, why the standard library is not enough, who maintains it. Keep the list short.

## Before opening a pull request

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Add tests with your change: the success case, bad input, and a scenario that mirrors real use. Capture changes should also pass `scripts\e2e.ps1` (elevated).

## Reporting bugs

Open an issue with your Windows version, what you expected and what happened. Do not paste IP addresses or personal data.
