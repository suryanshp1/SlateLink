# SlateLink Realtime Connection Optimization Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate WebSocket disconnects/desyncs and reduce end-to-end streaming and input latency to real-time levels across Rust (`slatelink-core`), Swift (`mac-shell`), and Web (`web-client`).

**Architecture:** Replace the single-task cancel-unsafe `tokio::select!` WebSocket loop with split reader/writer tasks backed by `watch::channel<Option<Arc<Vec<u8>>>>` (latest-frame-only, zero-copy fan-out), enable `TCP_NODELAY` on accepted sockets, move blocking OS calls off Tokio workers, fix the `0x02` JPEG-as-PNG frame header bug, stop unconditional motion-phase PNG spikes in `MediaEngine.swift`, and switch `web-client/app.js` to zero-copy `createImageBitmap` decoding with input coalescing and dead-socket detection.

**Tech Stack:** Rust (`axum 0.8.9`, `hyper 1.13.1`, `tokio 1.55.0`, offline crates only), Swift (`ScreenCaptureKit`, `ImageIO`, `CoreGraphics`), Vanilla JS (Canvas 2D, `createImageBitmap`, RFC 6455 WebSocket).

## Global Constraints

- **Offline Rust build only:** Do not add new crates to `Cargo.toml` (`cargo build --offline` / `cargo test --offline` must pass).
- **Preserve C ABI compatibility:** Existing `slatelink_*` symbols in `slatelink_core.h` must remain unchanged; new symbols are strictly additive.
- **Preserve revocation semantics:** Invalid/revoked WebSocket tokens continue to receive close code `4001`.
- **Target latency:** Immediate reconnect on drop (150 ms initial retry), zero head-of-line frame queueing, zero `read_frame` cancellation desync.

---

### Task 1: Fix `ws.rs` Write Coalescing, Read Buffering, Ping Helper, and Stress Test

**Files:**
- Modify: `crates/slatelink-core/src/ws.rs`

**Interfaces:**
- Produces: `pub async fn write_ping<W: AsyncWrite + Unpin>(writer: &mut W, data: &[u8]) -> io::Result<()>`
- Updates: `write_frame` coalesces header + payload into a single buffer before one `write_all` + `flush`; `HyperIo::poll_read` uses a 16 KiB buffer.

- [ ] **Step 1: Add `write_ping`, coalesce `write_frame`, and bump `HyperIo::poll_read` buffer to 16 KiB**
- [ ] **Step 2: Add concurrent binary-broadcast + JSON-input unit test in `ws.rs`**
- [ ] **Step 3: Run `cargo test --offline -p slatelink-core ws::`**
  Expected: PASS

---

### Task 2: Throttle `verify_device_token` Disk Writes in `security.rs`

**Files:**
- Modify: `crates/slatelink-core/src/security.rs`

**Interfaces:**
- Updates: `SecurityManager::verify_device_token` only calls `save_trusted()` when `last_ip` changes or `last_seen` is older than 60 seconds.

- [ ] **Step 1: Throttle `save_trusted()` inside `verify_device_token`**
- [ ] **Step 2: Run `cargo test --offline -p slatelink-core security::`**
  Expected: PASS

---

### Task 3: Add Fast Cached Accessibility & Bounds Path in `input.rs`

**Files:**
- Modify: `crates/slatelink-core/src/input.rs`

**Interfaces:**
- Produces: `pub struct InputRuntimeCache` caching `accessibility_trusted` (2 s TTL) and `DisplayBoundsRect` (1 s TTL, keyed by `Option<u32>`).
- Produces: `pub fn inject_macos_event_cached(...)` used by the server hot path while preserving `inject_macos_event(...)`.

- [ ] **Step 1: Add `InputRuntimeCache` and `inject_macos_event_cached`**
- [ ] **Step 2: Run `cargo test --offline -p slatelink-core input::`**
  Expected: PASS

---

### Task 4: Switch `session.rs` to Latest-Frame `watch` Channel & Fix `0x02` Header Mismatch

**Files:**
- Modify: `crates/slatelink-core/src/session.rs`

**Interfaces:**
- Replaces: `frame_tx: broadcast::Sender<Vec<u8>>` with `frame_tx: watch::Sender<Option<Arc<Vec<u8>>>>`.
- Adds: `active_ws_count: Arc<AtomicUsize>` and `pub fn has_active_subscribers(&self) -> bool`.
- Fixes: `EmitStaticSharpen` preserves `FRAME_TYPE_LIVE_JPEG` when `is_png == false` (never wraps JPEG bytes in `0x02` PNG header).
- Optimizes: `maybe_emit_synthetic_frame` renders PNG outside `state.inner.lock()`.
- Updates: `last_frame_packet(&self) -> Option<Arc<Vec<u8>>>`.

- [ ] **Step 1: Convert `frame_tx` to `watch::Sender<Option<Arc<Vec<u8>>>>`, add `active_ws_count`, fix `EmitStaticSharpen` header type, and move synthetic PNG render out of lock**
- [ ] **Step 2: Add unit test verifying JPEG bytes are never emitted with `FRAME_TYPE_STATIC_PNG_444`**
- [ ] **Step 3: Run `cargo test --offline -p slatelink-core`**
  Expected: PASS

---

### Task 5: Split WebSocket Tasks, Enable `TCP_NODELAY`, Surface-Aware Frame Gating, and Offload Blocking Calls in `server.rs` & `lib.rs`

**Files:**
- Modify: `crates/slatelink-core/src/server.rs`
- Modify: `crates/slatelink-core/src/lib.rs`
- Modify: `crates/slatelink-core/include/slatelink_core.h`

**Interfaces:**
- Adds: `struct NoDelayListener(TcpListener)` implementing `axum::serve::Listener` calling `set_nodelay(true)`.
- Replaces: single-task WS `tokio::select!` with dedicated **Reader Task** (cancel-safe `BufReader` + `read_frame`) and **Writer Task** (biased `select!` over high-priority `mpsc` control queue, latest-frame `watch` receiver, and 3 s keepalive ping / 10 s dead-peer timeout with write timeouts).
- Adds: `SetSurface` gating (skip binary frame writes when surface is `trackpad` / `deck` / `files`; immediately push latest cached frame when switching back to `display` / `touch`).
- Offloads: `pbcopy` / `pbpaste` into `tokio::task::spawn_blocking` outside `state.inner.lock()`.
- Updates: `slatelink_start` worker threads from `2` to `4`; adds `slatelink_has_subscribers(handle) -> bool`.
- Adds: end-to-end TCP WebSocket concurrency test verifying 0 disconnects under simultaneous 60 Hz binary frames + 120 Hz JSON input events.

- [ ] **Step 1: Implement `NoDelayListener`, split WS reader/writer tasks, keepalive/timeouts, surface gating, and `spawn_blocking` clipboard ops**
- [ ] **Step 2: Update `lib.rs` and `slatelink_core.h` with 4 worker threads and `slatelink_has_subscribers`**
- [ ] **Step 3: Add TCP WebSocket concurrent frame + input stress test in `server.rs`**
- [ ] **Step 4: Run `cargo test --offline`**
  Expected: PASS

---

### Task 6: Optimize `MediaEngine.swift` Capture Pipeline

**Files:**
- Modify: `mac-shell/Sources/SlateLinkApp/MediaEngine.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/Bridge.swift`

- [ ] **Step 1: Gate capture encoding when `slatelink_has_subscribers` is false**
- [ ] **Step 2: Replace unconditional every-45th-frame lossless PNG with a 150 ms debounced static-frame sharpen `DispatchWorkItem` (eliminates 1–2.5 MB Wi-Fi spikes during motion)**
- [ ] **Step 3: Raise `SCStream` ceiling to 60 fps (`timescale: 60`), set motion JPEG quality to `0.72`, throttle `onMetrics` to 500 ms, and auto-retry stream restart on transient errors**
- [ ] **Step 4: Verify Swift release build succeeds**

---

### Task 7: Optimize `web-client/app.js` Rendering, Input Coalescing, and Reconnect

**Files:**
- Modify: `web-client/app.js`

- [ ] **Step 1: Replace `buf.slice(17)` with zero-copy `new Uint8Array(buf, 17)` and decode frames via `createImageBitmap` (with `Image` fallback) + `{ alpha: false, desynchronized: true }` canvas context**
- [ ] **Step 2: Coalesce high-frequency `pointer_move_relative` and `scroll` via `requestAnimationFrame` accumulator and cap `stylus_move` / `pointer_move_absolute` rate while keeping down/up/click/key events immediate**
- [ ] **Step 3: Implement exponential backoff reconnect (150 ms → 300 ms → 600 ms → 1200 ms → 2000 ms + jitter) and a 6 s dead-socket watchdog**
- [ ] **Step 4: Fix `switchSurface` stale `lastFrameUrl` issue (rely on `set_surface` keyframe push + live canvas blit)**

---

### Task 8: Build, Stress-Test, and Verify End-to-End

- [ ] **Step 1: Run `cargo test --offline` and `MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release --offline`**
- [ ] **Step 2: Run `./scripts/verify-e2e.sh` and `./scripts/benchmark.sh`**
- [ ] **Step 3: Run `./scripts/build-app.sh` (verify macOS app bundle builds cleanly)**
