# Standout PRD Completion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close every high-impact P0/P1/P2 gap from `PRD.md` that can run cleanly offline/natively on macOS 15+ so SlateLink stands out on visual crispness, audio quality, input feel, security hygiene, and polish.

**Architecture:** Preserve the existing Dual-Boundary architecture (`slatelink-core` Rust staticlib + thin native SwiftUI/AppKit `mac-shell` + zero-install `web-client` PWA). Upgrade each layer along its natural strength: Rust owns the binary wire protocol, background OS-level watchdog release, offline Ed25519 license state, and safe Apple Shortcuts/volume/brightness dispatch; Swift owns real `Core Audio Process Tap` (`CATapMuteBehavior`), `ScreenCaptureKit` `dirtyRects` tile sharpening + display-level app scoping + `VTCompressionSession` hardware H.264, dynamic aspect-ratio `CGVirtualDisplay` (up to 4K/120 Hz), and `NSPasteboard` image sync; Web client adds touch hold-to-loupe, inertial momentum scroll, 3/4-finger gestures, stylus `twist`/proximity-exit, partial 4:4:4 tile compositing, WebCodecs H.264 decode, `sw.js` registration, and `pagehide` teardown.

**Tech Stack:** Rust 1.92 (`axum`, `tokio`, `ring`, `serde`), Swift 6.2 (`ScreenCaptureKit`, `VideoToolbox`, `AudioToolbox`/`CoreAudio` Process Tap, `CoreGraphics`, `Security`, `SwiftUI`/`AppKit`), Vanilla ES6 + WebCodecs + Canvas + Service Worker.

## Global Constraints

- Offline build must keep passing (`cargo build --release --offline`, `cargo test --offline`).
- No arbitrary remote shell execution from browser clients — only allowlisted actions and strictly validated Apple Shortcut names.
- Never crash if private `CGVirtualDisplay` selectors or `AudioHardwareCreateProcessTap` fail; always degrade cleanly.
- Maintain `dist/SlateLink-0.1.0.dmg` ≤ 15 MB and host RSS ≤ 25 MB idle / ≤ 55 MB active.
- Zero cloud relays, zero telemetry, opt-in clipboard sync and update checks.

---

### Task 1: Rust Core Protocol, Watchdog OS Release, Stylus Twist & Safe System Actions
**Files:**
- Modify: `crates/slatelink-core/src/protocol.rs`
- Modify: `crates/slatelink-core/src/input.rs`
- Modify: `crates/slatelink-core/src/config.rs`
- Modify: `crates/slatelink-core/src/session.rs`
- Modify: `crates/slatelink-core/src/server/mod.rs`
- Modify: `crates/slatelink-core/src/server/rest.rs`
- Modify: `crates/slatelink-core/src/server/ws_session.rs`
- Modify: `crates/slatelink-core/src/lib.rs`
- Modify: `crates/slatelink-core/include/slatelink_core.h`

Deliverables:
- Add binary frame types `FRAME_TYPE_H264_NALU = 0x06` (VideoToolbox H.264 Access Unit) and `FRAME_TYPE_SHARPEN_TILE = 0x07` (dirty-region 4:4:4 PNG tile with `[x u16][y u16][w u16][h u16][full_w u16][full_h u16][ts u64][png]`).
- Add `ClientMessage::SetClientViewport { width, height, dpr, orientation }` and `ClientMessage::RunShortcut { name }` (strictly validated name).
- Add `HostSnapshot.local_url` (`http://<slug>.local:<port>`), `client_viewport`, and `license_tier` / `license_updates_until`.
- Fix background 25 ms watchdog ticker in `server/mod.rs` to post a real macOS `CGEvent` release (`LeftUp` + `pressure=0.0` + tablet proximity-exit) when a stroke times out.
- Inject `kCGTabletEventRotation` (field 22) for `twist` and proximity metadata in `input.rs`.
- Wire `SystemAction { value }` for smooth Mac volume (`0..100`) and brightness control.
- Wire `verify_offline_license_key` into `ServerConfig` / `AppState` / C ABI (`slatelink_activate_license`, `slatelink_clear_license`) / `/api/host/license`.
- Expose `slatelink_push_sharpen_tile`, `slatelink_push_h264`, `slatelink_set_h264_requested`, `slatelink_set_local_speaker_muted`, and `slatelink_pop_pending_clipboard_image` for Swift `NSPasteboard` sync.
- Unit tests covering tile framing, viewport bounds, watchdog auto-release backend invocation, license activation/clear, and `.local` URL slug.

### Task 2: Real Core Audio Process Tap + VideoToolbox H.264 + `dirtyRects` Tile Sharpen
**Files:**
- Create: `mac-shell/Sources/SlateLinkApp/AudioTapEngine.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/MediaEngine.swift`

Deliverables:
- Implement `AudioTapEngine` using `CATapDescription` + `AudioHardwareCreateProcessTap` + private Aggregate Device on macOS 14.2+ with live `CATapMuteBehavior` (`mutedWhenTapped` / `unmuted`) local speaker muting and 48 kHz stereo PCM (with clean automatic fallback to `ScreenCaptureKit` audio).
- Upgrade `MediaEngine`:
  - `queueDepth = 2` (matching PRD low-latency target).
  - Read `SCStreamFrameInfo.dirtyRects`; gate identical frames to true 0 fps; accumulate dirty bounding box and emit cropped 4:4:4 PNG **sharpen tile** after 150 ms settle.
  - Display-level app scoping (`SCContentFilter(display:including:exceptingWindows:)`) for single-window capture on macOS 15+, falling back to `desktopIndependentWindow` only if needed.
  - Add hardware `VTCompressionSession` H.264 real-time encoder (Annex-B output with SPS/PPS on IDR, `AllowFrameReordering = false`) active when a Secure Context client requests `h264_supported`.

### Task 3: Dynamic `CGVirtualDisplay`, Keychain, `NSPasteboard` Image Sync & Mac UI Polish
**Files:**
- Modify: `mac-shell/Sources/SlateLinkApp/VirtualDisplay.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/KeychainStore.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/CoreClient.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/Bridge.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/MenuBarView.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/SettingsView.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/DashboardView.swift`

Deliverables:
- `VirtualDisplayManager` supports `match_client` (exact logical aspect ratio & portrait/landscape orientation), `4k` (`3840×2160`), and `120 Hz` refresh rate requests safely.
- `Bridge` wires `AudioTapEngine` (with `mute_local_speakers`), `MediaEngine` sharpen tiles & H.264 NALUs, `NSPasteboard` image write when clipboard sync is enabled, `.local` URL display, offline license key activation/clear, and `update_check_opt_in` toggle.
- `SettingsView`, `DashboardView`, and `MenuBarView` expose **Mute Mac Speakers**, **Display Scale (`Match Device` / `4K` / presets)**, **License Key Activation**, **Update Check Opt-In**, and **`.local` short URL**.

### Task 4: Web Companion Standout UX (Gestures, Tiles, WebCodecs, PWA)
**Files:**
- Modify: `web-client/app.js`
- Modify: `web-client/index.html`
- Modify: `web-client/styles.css`
- Modify: `tests/input-mapper.test.mjs`

Deliverables:
- Touch **Hold-to-Loupe** with fingertip vertical offset (both touch & stylus).
- Trackpad **Inertial Momentum Scrolling** (`momentum_phase` 1/2/3 physics loop).
- **3-Finger Drag** + **3/4-Finger Swipes** (Mission Control, App Exposé, Spaces Left/Right, Show Desktop) with subtle HUD toast feedback.
- Stylus **`twist` rotation** + explicit `proximity-exit` on `pointerleave`/`pointercancel`.
- Partial **4:4:4 Sharpen Tile compositing** (`0x07`) onto the display canvas.
- **WebCodecs `VideoDecoder` H.264 path** (`0x06`) in Secure Contexts (`127.0.0.1` / HTTPS) with instant fallback to JPEG/PNG.
- **Volume & Brightness sliders** + **Apple Shortcuts runner** + **Mute Mac Speakers** toggle.
- Emit `set_client_viewport` on connect and resize/orientation change.
- Register `/sw.js` inside Secure Contexts, add `pagehide` teardown, and use `requestFullscreen({ keyboardLock: 'browser' })` with safe fallback.

### Task 5: Release Pipeline & Full Verification
**Files:**
- Modify: `scripts/build-app.sh`
- Modify: `scripts/package-dmg.sh`
- Modify: `.github/workflows/release.yml`
- Modify: `ARCHITECTURE.md`

Deliverables:
- Support `SLATELINK_UNIVERSAL=1` (`arm64`+`x86_64` via `lipo`) and `SLATELINK_DEV_ID` + notarization/stapling in release scripts & workflow.
- Run `cargo test --offline`, `cargo clippy --all-targets --offline`, `node --test tests/input-mapper.test.mjs`, `./scripts/build-app.sh`, `./scripts/package-dmg.sh`, verify bundle size & runtime smoke test.
