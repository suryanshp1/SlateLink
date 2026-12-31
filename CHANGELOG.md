# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Open-source repository scaffolding: dual `MIT OR Apache-2.0` licensing (`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`), `README.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `Makefile`, `.gitignore`, `.gitattributes`, `.editorconfig`, `rustfmt.toml`, `clippy.toml`, and `.github/` CI, release, dependabot, and issue/PR templates.
- Release workflow parity & packaging updates: `arm64` DMG naming (`SlateLink-<version>-arm64.dmg` with basename `.sha256`), generated `appcast.xml`, optional Developer ID signing/notarization (`scripts/notarize.sh`), version bump helper (`scripts/bump-version.sh`), Homebrew tap sync (`suryanshp1/homebrew-tap`), and `SlateLink-web` release dispatch.

## [0.1.0] - 2026-12-30

### Added
- **Rust core (`slatelink-core`):**
  - Ed25519 host identity, 6-digit SAS pairing, SHA-256 device token auth, device revocation, and `0600` config persistence.
  - Optional offline Ed25519 license-key verification helper (`verify_offline_license_key`).
  - RFC 1918 interface scanner filtering VM adapters and `--usb-only` loopback isolation.
  - Runtime-probed `CGVirtualDisplay` check and 150 ms static-frame 4:4:4 sharpen detector.
  - `CGEvent` input injection with smooth trackpad acceleration and 100 ms stylus pressure/proximity auto-release watchdog.
  - Active-app context macro deck presets and Core Audio Process Tap (`macOS 14.2+`) OS capability probe.
  - Pure-Rust RFC 6455 binary WebSocket (`ring` SHA-1), Axum HTTP/1.1 server, QR SVG generator, and sanitized LAN file upload.
  - C ABI (`slatelink_core.h`) for the native macOS shell.
- **Headless CLI (`slatelink-cli`):** `--port`, `--usb-only`, `--auto-approve-local`, and `--print-snapshot`.
- **Native macOS shell (`mac-shell/`):** SwiftUI/AppKit `LSUIElement` menu-bar app with `MenuBarView`, `SettingsView`, `MediaEngine` (`ScreenCaptureKit` + ImageIO), `VirtualDisplayManager`, `MenuBarScraper`, `BonjourPublisher`, and `KeychainStore`.
- **Embedded web companion (`web-client/`):** Offline PWA with Display, Touch & Stylus, Trackpad, Macro Deck, Files & Clipboard, and Teleprompter Flip modes plus bundled Figtree font (SIL OFL 1.1).
- **Packaging & scripts:** `scripts/build-app.sh`, `scripts/package-dmg.sh`, `scripts/verify-e2e.sh`, `scripts/benchmark.sh`, Homebrew Cask template (`packaging/slatelink.rb`), and Sparkle appcast template (`packaging/appcast.xml`).
