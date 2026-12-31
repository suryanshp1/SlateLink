<div align="center">

<img src="./web-client/icon.svg" alt="SlateLink logo" width="88" height="88" />

# SlateLink

**Turn any phone, tablet, or browser into a fast, zero-cloud touchscreen, trackpad, second display, and macro deck for your Mac.**

<p>
  <a href="https://github.com/suryanshp1/SlateLink/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/suryanshp1/SlateLink/ci.yml?style=flat-square&label=CI&color=0F6842" alt="CI Status" />
  </a>
  <a href="./LICENSE-MIT">
    <img src="https://img.shields.io/badge/license-MIT%20%7C%20Apache--2.0-EC5B2A?style=flat-square" alt="License: MIT or Apache-2.0" />
  </a>
  <a href="#requirements">
    <img src="https://img.shields.io/badge/macOS-14.0%2B-1C1917?style=flat-square&logo=apple&logoColor=white" alt="macOS 14.0+" />
  </a>
  <a href="./Cargo.toml">
    <img src="https://img.shields.io/badge/Rust-2021%20edition-D6491A?style=flat-square&logo=rust&logoColor=white" alt="Rust 2021 edition" />
  </a>
  <a href="./mac-shell/Package.swift">
    <img src="https://img.shields.io/badge/Swift-6.0%2B-5C544C?style=flat-square&logo=swift&logoColor=white" alt="Swift 6.0+" />
  </a>
  <a href="#security--privacy">
    <img src="https://img.shields.io/badge/cloud-none%20%7C%20local%20only-0F6842?style=flat-square" alt="Zero Cloud" />
  </a>
</p>

<p>
  <a href="#features">Features</a> &nbsp;&middot;&nbsp;
  <a href="#quick-start">Quick Start</a> &nbsp;&middot;&nbsp;
  <a href="#architecture">Architecture</a> &nbsp;&middot;&nbsp;
  <a href="#protocol--api">Protocol &amp; API</a> &nbsp;&middot;&nbsp;
  <a href="#security--privacy">Security</a> &nbsp;&middot;&nbsp;
  <a href="#roadmap">Roadmap</a>
</p>

</div>

---

| 🔒 Zero Cloud | ⚡ Native Footprint | 📱 Zero-Install Client | 🎯 Crisp Text |
| :--- | :--- | :--- | :--- |
| No accounts, relays, or telemetry. Traffic stays on your LAN or USB-C loopback. | Rust core + SwiftUI shell (`~12 MB` `.app` / `5.7 MB` `.dmg`). No Electron or Tauri WebView. | Embedded offline-friendly PWA served straight from your Mac—scan a QR code and go. | VideoToolbox H.264, `ScreenCaptureKit` dirty-rect gating, and lossless 4:4:4 PNG sharpen tiles. |

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🔐 Pairing &amp; Identity</h3>
      <p>Ed25519 host identity, rotating QR SVG pairing (<code>/api/qr.svg</code>), 6-digit Short Authentication String (SAS) confirmation, explicit per-device approval, SHA-256 hashed device tokens, live session revocation, and <code>0600</code> config persistence.</p>
    </td>
    <td width="50%" valign="top">
      <h3>🖥️ Display &amp; Hardware Encoding</h3>
      <p>Runtime-probed <code>CGVirtualDisplay</code> (<code>objc_getClass</code> safety checks) with sleep teardown, low-latency <code>ScreenCaptureKit</code> capture (<code>queueDepth = 2</code>), hardware <b>VideoToolbox H.264</b> Annex-B encoding for WebCodecs, and <code>150 ms</code> settled dirty-rect lossless <b>4:4:4 PNG sharpen tiles</b>.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>✍️ Touch, Trackpad &amp; Stylus</h3>
      <p><code>CGEvent</code> injection for 1:1 absolute touch, relative trackpad with inertial scroll and modifier chords, hold-to-loupe, palm rejection, and a <b>100 ms</b> stylus pressure/proximity auto-release watchdog.</p>
    </td>
    <td width="50%" valign="top">
      <h3>🔊 Driverless Audio Streaming</h3>
      <p>Native macOS 14.2+ <b>Core Audio Process Tap</b> (<code>AudioTapEngine</code>) with optional local speaker muting (<code>CATapMuteBehavior.mutedWhenTapped</code>) and 48 kHz stereo PCM streaming, falling back cleanly to <code>ScreenCaptureKit</code> audio.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ Context Macro Decks &amp; Menus</h3>
      <p>Active-app macro decks synced with macOS frontmost app changes via <code>NSWorkspace</code>, running-app switching, window targeting, and live Accessibility menu-bar scraping (<code>MenuBarScraper</code>).</p>
    </td>
    <td width="50%" valign="top">
      <h3>📂 Files &amp; Clipboard</h3>
      <p>Authenticated local file drop with path-traversal sanitization (saved to <code>~/Downloads/SlateLink</code>) and opt-in clipboard sync supporting text plus validated raster images.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧭 Native macOS Shell</h3>
      <p>Menu-bar popover (<code>MenuBarView</code>) for instant QR approval and pause/resume, plus a 6-tab SwiftUI studio dashboard (<i>Overview, Devices, Permissions, Streaming, General, Privacy</i>), Keychain storage, and native Bonjour (<code>_slatelink._tcp.local.</code>) publishing.</p>
    </td>
    <td width="50%" valign="top">
      <h3>🌐 Embedded Web Companion</h3>
      <p>Zero-install PWA (<code>web-client/</code>) compiled into the Rust binary with bundled <b>Figtree</b> font (SIL OFL 1.1). Dedicated modes for Display, Touch &amp; Stylus, Trackpad, Macro Deck, Files, and Teleprompter H/V flip.</p>
    </td>
  </tr>
</table>

---

## Requirements

| Requirement | Details |
| :--- | :--- |
| **macOS** | `14.0` (Sonoma) or newer &nbsp;·&nbsp; `14.2+` recommended for driverless Core Audio Process Tap |
| **Rust** | Stable toolchain, edition `2021` (built & tested with Rust `1.92.0`) |
| **Swift** | Swift `6.0+` / Xcode Command Line Tools (to build `mac-shell`) |
| **Permissions** | **Screen Recording** and **Accessibility** (required for capture & input injection in `SlateLink.app`) |

---

## Quick Start

### Install via Homebrew

```bash
brew install --cask suryanshp1/tap/slatelink
```

If macOS Gatekeeper blocks the first launch of an ad-hoc signed build:

```bash
xattr -cr /Applications/SlateLink.app
```

Website & docs: [slatelink-web.pages.dev](https://slatelink-web.pages.dev)

### 1. Run Tests

```bash
cargo test                         # Rust core & protocol unit tests
node --test tests/input-mapper.test.mjs  # Web companion coordinate mapping tests
```

### 2. Start the Headless CLI Server

```bash
cargo run --release -p slatelink-cli -- --port 8420 --usb-only
```

Open `http://127.0.0.1:8420` in your browser, or omit `--usb-only` to bind to your selected RFC 1918 LAN interface.

| Flag | Description |
| :--- | :--- |
| `--port <PORT>` | Override the listening port (`1..=65535`) |
| `--usb-only` | Bind strictly to `127.0.0.1` for USB-C tunneling or untrusted Wi-Fi |
| `--auto-approve-local` | Auto-approve pairing requests *(development & E2E testing only)* |
| `--print-snapshot` | Print the host capability & config snapshot as JSON and exit |

### 3. Build the Native macOS App & DMG

```bash
./scripts/build-app.sh      # Builds Rust staticlib + CLI + SwiftUI shell -> dist/SlateLink.app
./scripts/package-dmg.sh    # Packages dist/SlateLink-0.1.0-arm64.dmg (+ .sha256)
```

Set `SLATELINK_UNIVERSAL=1` for an `arm64 + x86_64` universal build, or `SLATELINK_DEV_ID` / `SLATELINK_NOTARY_PROFILE` to sign and notarize.

### 4. Verify & Benchmark

```bash
./scripts/verify-e2e.sh     # End-to-end pairing, upload sanitization, headers & security guards
./scripts/benchmark.sh      # Local HTTP RTT (p50/p95), host RSS, and bundle size SLO check
```

<details>
<summary><b>Makefile targets</b></summary>

```text
build        Build Rust workspace in release mode
test         Run Rust unit tests
fmt          Format Rust code (rustfmt)
fmt-check    Check Rust formatting without modifying files
lint         Run Clippy across all targets
lint-strict  Run Clippy with -D warnings
check        Run lint + test
app          Build native dist/SlateLink.app bundle
dmg          Package dist/SlateLink-0.1.0-arm64.dmg
verify       Run scripts/verify-e2e.sh
bench        Run scripts/benchmark.sh
clean        Remove target/, mac-shell/.build/, and dist/
```

</details>

---

## Architecture

SlateLink keeps a strict dual-boundary split between the **thin native macOS shell** (platform capture, encoding, audio, Keychain, Bonjour, UI) and the **Rust core** (crypto, pairing, network isolation, protocol framing, input safety, HTTP/WS server).

```mermaid
flowchart LR
  subgraph MAC["mac-shell (SwiftUI + AppKit · LSUIElement)"]
    UI["DashboardView & MenuBarView"]
    MEDIA["MediaEngine (ScreenCaptureKit)"]
    VT["VideoToolboxEncoder (H.264)"]
    AUDIO["AudioTapEngine (macOS 14.2+)"]
    VDISP["VirtualDisplayManager"]
    BONJ["BonjourPublisher & MenuBarScraper"]
  end

  subgraph CORE["crates/slatelink-core (Rust staticlib + rlib)"]
    SEC["security · network · config"]
    DISP["display · input · macros · audio"]
    SRV["Axum HTTP/1.1 + RFC 6455 WS"]
  end

  subgraph CLIENT["web-client (Embedded PWA)"]
    WEB["Display · Touch/Stylus · Trackpad · Deck · Files"]
  end

  UI -- "Control JSON (C ABI)" --> SEC
  MEDIA & VT & AUDIO -- "Raw frames / PCM" --> SRV
  VDISP -. "Display ID" .-> MEDIA
  BONJ -. "_slatelink._tcp.local." .-> WEB
  SRV -- "HTTP/1.1 + Binary WS (0x01–0x07)" --> WEB
  WEB -- "Input, macros, uploads" --> SRV
```

For deeper design rationale and offline build trade-offs, see [ARCHITECTURE.md](./ARCHITECTURE.md).

---

## Protocol & API

### Binary WebSocket Frames

Frames travel over RFC 6455 binary WebSocket messages with big-endian headers (17 bytes standard, 21 bytes for sharpen tiles):

| Type | Name | Header | Payload |
| :---: | :--- | :--- | :--- |
| `0x01` | Live JPEG | `[type][w u32][h u32][ts_us u64]` | Baseline JPEG frame |
| `0x02` | Static 4:4:4 PNG | `[type][w u32][h u32][ts_us u64]` | Full lossless 4:4:4 PNG |
| `0x03` | Cursor State | `[type][w u32][h u32][ts_us u64]` | Cursor metadata |
| `0x04` | Live PNG | `[type][w u32][h u32][ts_us u64]` | Live PNG frame |
| `0x05` | Audio PCM | `[type][rate u32][ch u32][ts_us u64]` | Little-endian `i16` PCM |
| `0x06` | H.264 NALU | `[type][w u32][h u32][ts_us u64][flags u8]` | Annex-B access unit (bit 0 = keyframe) |
| `0x07` | Sharpen Tile | `[type][x,y,w,h,fw,fh u16][ts_us u64]` | Cropped lossless 4:4:4 PNG tile |

<details>
<summary><b>REST &amp; WebSocket endpoints</b></summary>

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/health` | Public | Liveness check |
| `GET` | `/api/info` | Public | Host metadata, bind mode, and capability probes |
| `GET` | `/api/qr.svg` | Public | Pairing QR SVG (URL + fingerprint + nonce) |
| `POST` | `/api/pair/request` | Public | Start pairing; returns `request_id` and 6-digit SAS |
| `GET` | `/api/pair/status` | Nonce-bound | Poll approval status (`?id=...&nonce=...`) |
| `GET` | `/api/files` | Device token | List recent LAN file transfers |
| `POST` | `/api/files/upload` | Device token | Upload sanitized file to `~/Downloads/SlateLink` |
| `GET` | `/api/host/snapshot` | Loopback + Host/Origin | Full host state for shell & diagnostics |
| `POST` | `/api/host/pair/approve` | Loopback + Host/Origin | Approve pending pairing request |
| `POST` | `/api/host/pair/reject` | Loopback + Host/Origin | Reject pending pairing request |
| `POST` | `/api/host/pair/rotate` | Loopback + Host/Origin | Rotate pairing QR nonce and expiry |
| `POST` | `/api/host/device/revoke` | Loopback + Host/Origin | Revoke trusted device and drop live WS |
| `POST` | `/api/host/active-app` | Loopback + Host/Origin | Update frontmost Mac app & push macro deck |
| `POST` | `/api/host/windows` | Loopback + Host/Origin | Sync capturable macOS windows list |
| `POST` | `/api/host/running-apps` | Loopback + Host/Origin | Sync running macOS applications list |
| `POST` | `/api/host/app-menus` | Loopback + Host/Origin | Sync Accessibility-scraped app menu bar items |
| `POST` | `/api/host/license` | Loopback + Host/Origin | Verify optional offline Ed25519 license key |
| `GET` | `/ws` | Device token | Upgraded RFC 6455 binary + JSON session |

</details>

---

## Security & Privacy

SlateLink is engineered for strict local-network operation—**no analytics, no crash reporters, no cloud relays**.

| Transport Mode | Bind Address | Browser Secure Context | Best For |
| :--- | :--- | :---: | :--- |
| **USB-Only (`--usb-only`)** | `127.0.0.1` | Yes (`WebCodecs`, `Wake Lock`, `Clipboard`, SW) | Untrusted/shared Wi-Fi & lowest latency |
| **Local Wi-Fi (Path A)** | Selected RFC 1918 LAN IP | No (plain HTTP/WS for zero cert prompts) | Trusted home/studio Wi-Fi, instant QR access |
| **Path B *(planned)*** | QUIC / WebTransport + 14-day ECDSA | Yes (QR `serverCertificateHashes` pinning) | Full Secure Context APIs over Wi-Fi |

Key defenses built in today:

- **Explicit pairing:** 6-digit SAS verification, rotating QR nonce, fingerprint mismatch blocking, `client_nonce`-bound status polling, 5-minute TTL, and capped pending queue.
- **Interface filtering:** RFC 1918 selection ignores VM adapters (`192.168.56.x`) and VPN interfaces; listener supports live rebinding.
- **DNS-rebinding protection:** Loopback-only `/api/host/*` endpoints strictly validate `Host` and `Origin` headers.
- **Safe uploads & clipboard:** Path-traversal filename sanitization and raster-only clipboard image validation.

Please report security issues privately—see [SECURITY.md](./SECURITY.md).

---

## Roadmap

**Shipped in `v0.1.0`**
- Rust core (`slatelink-core`) with Axum HTTP/1.1, pure-Rust RFC 6455 binary WebSocket (`ring` SHA-1), Ed25519 identity + SAS pairing, RFC 1918 filtering, and C ABI (`slatelink_core.h`).
- Native macOS shell (`mac-shell`) with 6-tab warm-studio `DashboardView`, `MenuBarView`, `SettingsView`, `ScreenCaptureKit` capture, `VideoToolbox` H.264 encoder, 4:4:4 sharpen tiles, `AudioTapEngine` (`macOS 14.2+`), runtime-probed `CGVirtualDisplay`, `MenuBarScraper`, `BonjourPublisher`, and `KeychainStore`.
- Embedded offline PWA (`web-client/`) with bundled Figtree font, Display / Touch & Stylus / Trackpad / Macro Deck / Files modes, and Teleprompter H/V flip.
- Headless CLI (`slatelink-cli`), DMG/universal build scripts, E2E verification, and benchmark suite.

**Planned next**
- `quinn` + `web-transport-quinn` Path B HTTP/3 WebTransport with `rcgen` 14-day ECDSA certificate rotation.
- `str0m` WebRTC media tracks for NAT-less peer transport and jitter recovery.
- Opus audio compression for lower Wi-Fi bandwidth.
- Sparkle EdDSA auto-updates, Developer ID notarization, and native iOS / Android clients.

---

## Repository Layout

```text
.
├── crates/
│   ├── slatelink-core/        # Rust core library (rlib + staticlib + slatelink_core.h)
│   │   └── src/server/        # Modular Axum router, REST, WS session, uploads, guards, assets
│   └── slatelink-cli/         # Headless CLI binary (`slatelink`)
├── mac-shell/                 # Native SwiftUI/AppKit menu-bar host (SwiftPM)
│   └── Sources/SlateLinkApp/  # Dashboard, MediaEngine, VideoToolbox, AudioTap, Bonjour, Keychain
├── web-client/                # Embedded zero-install PWA & bundled Figtree (SIL OFL 1.1)
├── packaging/                 # Homebrew Cask template & Sparkle appcast template
├── scripts/                   # build-app, package-dmg, generate-icon, verify-e2e, benchmark
├── tests/                     # Web companion coordinate-mapper tests (node:test)
├── ARCHITECTURE.md            # Detailed design blueprint & trade-offs
├── CHANGELOG.md               # Release history
└── PRD.md                     # Market analysis & product requirements
```

---

## Optional Offline License-Key Module

`slatelink_core::security` retains an optional offline Ed25519 license-key verifier (`verify_offline_license_key`) and status structs for downstream distributions that want to offer signed commercial builds. This open-source repository itself is completely free under `MIT OR Apache-2.0`.

---

## Contributing & License

Contributions are welcome—see [CONTRIBUTING.md](./CONTRIBUTING.md) and our [Code of Conduct](./CODE_OF_CONDUCT.md) before opening an issue or pull request.

Dual-licensed under either:

- **Apache License, Version 2.0** ([LICENSE-APACHE](./LICENSE-APACHE))
- **MIT License** ([LICENSE-MIT](./LICENSE-MIT))

at your option. Third-party attributions (including the bundled **Figtree** font under SIL OFL 1.1) are listed in [NOTICE](./NOTICE).

<sub>Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in SlateLink by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.</sub>
