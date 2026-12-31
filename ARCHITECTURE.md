# SlateLink Architecture Blueprint

This document describes the concrete architecture implemented inside this workspace.

## 1. Dual-Boundary Design

```text
┌────────────────────────────────────────────────────────────────────────────┐
│  Native macOS Shell (SwiftUI + AppKit, com.slatelink.app, LSUIElement)     │
│  • MenuBarView (QR, SAS approval, USB-Only toggle, connected devices)      │
│  • SettingsView (Display, 4:4:4 sharpen, Audio, Privacy, Trusted devices)  │
│  • MediaEngine (ScreenCaptureKit, ImageIO JPEG/PNG, NSWorkspace observer)  │
│  • VirtualDisplayManager (runtime-probed CGVirtualDisplay + sleep teardown)│
└───────────────────┬────────────────────────────────────┬───────────────────┘
                    │ Control JSON (C ABI)               │ Hot-path raw bytes
                    ▼                                    ▼
┌────────────────────────────────────────────────────────────────────────────┐
│  slatelink-core (Rust staticlib + rlib)                                    │
│  • security.rs   Ed25519 identity, 6-digit SAS, SHA-256 device tokens,     │
│                  0600 persistence, path-traversal filename sanitization    │
│  • network.rs    RFC 1918 interface scanner (filters 192.168.56.x / VPN)   │
│  • display.rs    objc_getClass probe + 150 ms static-frame 4:4:4 detector  │
│  • input.rs      CGEvent injector + 100 ms stylus pressure watchdog        │
│  • macros.rs     Active-app context macro deck presets                     │
│  • audio.rs      Core Audio Process Tap (macOS 14.2+) capability probe     │
│  • ws.rs         Pure-Rust RFC 6455 binary WebSocket (ring SHA-1)          │
│  • server.rs     Axum HTTP/1.1 + REST + embedded offline PWA web client    │
│  • transport_quic.rs  Path B QUIC/WebTransport readiness descriptor        │
└────────────────────────────────────┬───────────────────────────────────────┘
                                     │ HTTP/1.1 + Binary WS (17-byte header)
                                     ▼
┌────────────────────────────────────────────────────────────────────────────┐
│  Zero-Install Web Companion (web-client/, embedded into Rust binary)       │
│  • Pairing Spotlight (Taste Skill 2.6 + bundled Figtree OFL)               │
│  • Display (Live + 4:4:4 Sharp, Teleprompter Flip H/V, Fullscreen)         │
│  • Touch & Stylus (1:1 mapping, Hold-to-loupe, Palm reject, Pressure/Tilt) │
│  • Trackpad (Pointer capture, Inertial scroll, Gestures, Modifiers, Keys)  │
│  • Macro Deck (Auto-switches with Mac frontmost app + media/system keys)   │
│  • Files & Clipboard (Local drag-and-drop, opt-in clipboard sync)          │
└────────────────────────────────────────────────────────────────────────────┘
```

## 2. Binary Frame Protocol (Path A WebSocket)

Header (17 bytes, big-endian):
- `[0]` frame type: `0x01` Live JPEG, `0x02` Static 4:4:4 PNG Sharpen, `0x03` Cursor State, `0x04` Live PNG
- `[1..5]` width (`u32`)
- `[5..9]` height (`u32`)
- `[9..17]` host timestamp microseconds (`u64`)
- `[17..]` encoded frame payload

## 3. REST API Surface

| Method | Path | Auth | Purpose |
| --- | --- | --- | --- |
| `GET` | `/api/health` | Public | Liveness check |
| `GET` | `/api/info` | Public | Host metadata, bind mode, capability probes |
| `GET` | `/api/qr.svg` | Public | Pairing QR code SVG (URL + fingerprint + nonce) |
| `POST` | `/api/pair/request` | Public | Initiates pairing; returns `request_id` + 6-digit SAS |
| `GET` | `/api/pair/status?id=...&nonce=...` | Public (nonce-bound) | Polls approval status; requires matching `client_nonce` |
| `GET` | `/api/files` | Bearer / query token | Lists recent LAN file transfers |
| `POST` | `/api/files/upload?filename=...` | Bearer / query token | Saves sanitized file to `~/Downloads/SlateLink` |
| `GET` | `/api/host/snapshot` | Loopback + `Host`/`Origin` | Full host state for local shell/diagnostics |
| `POST` | `/api/host/pair/approve` | Loopback + `Host`/`Origin` | Approves pending device |
| `POST` | `/api/host/pair/reject` | Loopback + `Host`/`Origin` | Rejects pending device |
| `POST` | `/api/host/device/revoke` | Loopback + `Host`/`Origin` | Revokes trusted device and disconnects live WS |
| `POST` | `/api/host/active-app` | Loopback + `Host`/`Origin` | Updates frontmost Mac app & pushes macro deck |
| `GET` | `/ws?token=...` | Device token | Upgraded RFC 6455 binary + JSON session |

## 4. Honest Offline Build Trade-Offs

This workspace was built offline without crates.io access (proxy returned HTTP 403), using cached crates only:
- **Implemented & runnable now**: Axum HTTP/1.1, pure-Rust RFC 6455 binary WebSocket, Ed25519 identity + SAS pairing, RFC 1918 interface filtering, `CGEvent` input injection with 100 ms stylus watchdog, runtime-probed `CGVirtualDisplay`, `ScreenCaptureKit` + `ImageIO` frame engine, 150 ms static-frame 4:4:4 sharpen detector, Core Audio Process Tap OS probe, active-app macro decks, sanitized file drop, opt-in clipboard sync, and native SwiftUI menu-bar `.app` bundle.
- **Honest Secure-Context reality**: Over plain `http://<LAN-IP>`, browsers block `WebCodecs`, `WebTransport`, `navigator.wakeLock`, `navigator.clipboard`, and full Service Worker PWA caching. Path A serves HTTP/WS for zero-prompt LAN access, while USB-Only loopback (`127.0.0.1`) already acts as a Secure Context. Path B (`quinn` + `web-transport-quinn` + 14-day ECDSA `rcgen` certs pinned via QR `serverCertificateHashes`) unlocks those APIs over Wi-Fi without browser warnings.
