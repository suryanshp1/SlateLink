# Contributing to SlateLink

Thank you for helping improve SlateLink! This guide covers local setup, code style, testing, and how to submit pull requests.

## Prerequisites

- **macOS 14.0+** (required for `ScreenCaptureKit`, `CGVirtualDisplay` probing, and `mac-shell`)
- **Rust** stable toolchain (edition 2021) with `rustfmt` and `clippy`
- **Swift 6.0+** (via Xcode or Xcode Command Line Tools)
- **Python 3** and `curl` (used by `scripts/verify-e2e.sh` and `scripts/benchmark.sh`)

## Development Workflow

1. **Fork and branch** from `main`:
   ```bash
   git checkout -b feat/your-change
   ```
2. **Make focused changes** keeping Rust core logic inside `crates/slatelink-core/` and native macOS UI/framework glue inside `mac-shell/`.
3. **Format and lint** before committing:
   ```bash
   cargo fmt --check
   cargo clippy --all-targets
   ```
   *(CI currently treats formatting drift and existing `# Safety` / style warnings as non-blocking until the initial cleanup PR lands; new code should be formatted with `cargo fmt` and introduce no new Clippy warnings.)*
4. **Run tests and builds**:
   ```bash
   cargo test
   ./scripts/build-app.sh
   ./scripts/verify-e2e.sh
   ```
   (Or run `make check` for formatting, clippy, and Rust tests.)

## Architecture Guidelines

- **Keep hot-path media zero-copy / raw-bytes:** do not serialize video frames through JSON control messages.
- **Keep private macOS APIs crash-safe:** always verify Objective-C classes and selectors dynamically (`objc_getClass` / `class_getInstanceMethod`) and degrade gracefully if unavailable.
- **Preserve zero-cloud privacy:** do not add telemetry, outbound network calls, or mandatory account flows.
- **Fail closed on security boundaries:** host control routes (`/api/host/*`) must stay loopback-only, file uploads must stay sanitized, and input watchdogs must always release stuck press states.

## Web Companion Guidelines

- `web-client/` is embedded directly into `slatelink-core` and must stay self-contained (no external CDN scripts, stylesheets, or tracking beacons).
- Keep the bundled Figtree font license intact (`web-client/OFL.txt`).

## Pull Request Checklist

- [ ] Changes are scoped to a single concern and include concise rationale.
- [ ] `cargo fmt` applied to touched files and no new `cargo clippy --all-targets` warnings introduced.
- [ ] `cargo test` passes with new unit tests covering changed core logic.
- [ ] `swift build --package-path mac-shell -c release` passes if `mac-shell/` or C ABI headers (`crates/slatelink-core/include/slatelink_core.h`) were changed.
- [ ] Documentation (`README.md`, `ARCHITECTURE.md`, or `CHANGELOG.md`) is updated when behavior, flags, or APIs change.

## Commit Style

Prefer short, imperative, Conventional Commit prefixes:

- `feat: add single-window capture selector`
- `fix: sanitize trailing dots in upload filenames`
- `docs: update binary frame header table`
- `chore: bump tokio to 1.54`

## Licensing of Contributions

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in SlateLink by you, as defined in the Apache-2.0 license, shall be dual-licensed under **MIT OR Apache-2.0**, without any additional terms or conditions.
