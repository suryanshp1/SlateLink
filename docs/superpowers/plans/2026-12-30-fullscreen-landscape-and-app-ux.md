# SlateLink Fullscreen Landscape & App UX Improvement Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver real fullscreen landscape viewing on mobile (iOS Safari + Android Chrome) and desktop for both Display and Touch surfaces, plus high-impact companion UX upgrades across `web-client/` and `mac-shell/`.

**Architecture:** Pair native Fullscreen + Screen Orientation Lock (`requestFullscreen({ navigationUI: 'hide' })` + `screen.orientation.lock('landscape')`) on Android/desktop with a rock-solid CSS Theater Fullscreen fallback (`.is-pseudo-fullscreen`) and a 1-tap `Rotate 90°` transform for iOS Safari / orientation-locked phones. Add Screen Wake Lock, zoomed pan/drag, Fit/Fill toggle, auto-hiding safe-area HUD, and persisted preferences on the web client, plus live telemetry, one-click restart, and quality/diagnostics controls in the macOS menu-bar shell.

**Tech Stack:** Vanilla JS/CSS/HTML (`web-client/`, embedded into Rust via `include_str!`), SwiftUI (`mac-shell/`), Rust C ABI (`slatelink-core`).

## Global Constraints

- **Offline build only:** Zero new npm or Cargo dependencies.
- **Cross-browser honesty:** iOS Safari does not support `Element.requestFullscreen()` on `<div>` or `screen.orientation.lock('landscape')`; never rely on those alone—always degrade to CSS theater fullscreen + optional `Rotate 90°`.
- **Exact stylus mapping:** On the `Touch` surface, coordinate normalization (`normPos`) must account for rotation/fit transforms before sending `pointer_move_absolute` / `stylus_move`.
- **Preserve accessibility:** Escape / back button exits fullscreen cleanly; HUD remains keyboard-focusable; honor `prefers-reduced-motion: reduce`.

---

### Task 1: Unified Fullscreen + Landscape Orientation Controller (`web-client/app.js` + `styles.css` + `index.html`)

**Files:**
- Modify: `web-client/index.html` (add `stage-hud` with Fullscreen/Rotate/Fit/Refresh/Exit controls to **both** `#display-stage` and `#touch-stage`; add `#btn-exit-fs` and `#btn-rotate-view`)
- Modify: `web-client/styles.css` (add `.is-pseudo-fullscreen`, `.is-rotated-90`, safe-area inset HUD padding, auto-hide `.hud-idle`)
- Modify: `web-client/app.js` (add `enterFullscreen(surface)`, `exitFullscreen()`, `toggleRotate90()`, `scheduleHudHide()`)

**Behavior Spec:**
1. **`enterFullscreen(stageEl)`:**
   - Try native `stageEl.requestFullscreen({ navigationUI: 'hide' })` (fallback to plain `requestFullscreen()`).
   - On success, attempt `screen.orientation?.lock?.('landscape').catch(() => {})`.
   - Always apply `body.classList.add('is-stage-fullscreen')` and `stageEl.classList.add('is-pseudo-fullscreen')` if native fullscreen is unsupported (iOS Safari) or rejected.
   - Start **Wake Lock** (`acquireWakeLock()`).
   - Start **3 s HUD auto-hide timer** (wakes on pointer/tap/mousemove).
2. **`exitFullscreen()`:**
   - Call `document.exitFullscreen()` if `document.fullscreenElement`.
   - Call `screen.orientation?.unlock?.()` inside `try/catch`.
   - Remove `.is-stage-fullscreen`, `.is-pseudo-fullscreen`, `.is-rotated-90`, `.hud-idle`.
   - Release **Wake Lock** (`releaseWakeLock()`).
3. **1-Tap `Rotate 90°` (`toggleRotate90()`):**
   - For portrait-locked iPhones or browsers that block `orientation.lock`.
   - Applies `.is-rotated-90` on the stage inner wrapper: swaps effective layout bounds (`width: 100dvh; height: 100dvw; transform: rotate(90deg)`) centered at `50% / 50%`.
   - Updates `Touch` surface `normPos(ev)` to inverse-rotate pointer coordinates by `-90°` so stylus/touch taps land on the exact Mac pixel.
4. **Sync Events:** Listen to `fullscreenchange` and `keydown` (`Escape` exits pseudo-fullscreen; `f` toggles fullscreen when not typing in an input).

```css
/* Core CSS contract */
body.is-stage-fullscreen {
  overflow: hidden;
  overscroll-behavior: none;
}

.canvas-stage.is-pseudo-fullscreen {
  position: fixed;
  inset: 0;
  z-index: 100;
  width: 100dvw;
  height: 100dvh !important;
  max-height: 100dvh !important;
  border-radius: 0;
  border: 0;
  padding: env(safe-area-inset-top) env(safe-area-inset-right)
           env(safe-area-inset-bottom) env(safe-area-inset-left);
}

.canvas-stage.is-rotated-90 .stage-rotate-layer {
  width: 100dvh;
  height: 100dvw;
  transform: rotate(90deg);
  transform-origin: center center;
  display: flex;
  align-items: center;
  justify-content: center;
  flex: none;
}

.canvas-stage.hud-idle .stage-hud {
  opacity: 0;
  pointer-events: none;
}
```

- [ ] **Step 1:** Wrap `<canvas>` in `.stage-rotate-layer` inside both `#display-stage` and `#touch-stage`.
- [ ] **Step 2:** Add unified `stage-hud` buttons: `Fit / Fill`, `Rotate 90°`, `Refresh`, `Fullscreen / Exit`.
- [ ] **Step 3:** Implement `enterFullscreen`, `exitFullscreen`, `toggleRotate90`, `scheduleHudHide`, and `fullscreenchange` sync in `app.js`.
- [ ] **Step 4:** Verify `Escape`, HUD auto-hide/wake, and `Rotate 90°` coordinate inverse-mapping.

---

### Task 2: Screen Wake Lock API & Zoomed Pan/Drag (`web-client/app.js`)

**Files:**
- Modify: `web-client/app.js`
- Modify: `web-client/styles.css`

**Behavior Spec:**
1. **Wake Lock:**
   - Acquire `navigator.wakeLock.request('screen')` when entering fullscreen or streaming actively on Display/Touch.
   - Automatically re-acquire on `visibilitychange` when returning to foreground.
   - Gracefully no-op on browsers without `navigator.wakeLock`.
2. **Pan while zoomed (`displayZoom > 1.02`):**
   - Track `state.panX`, `state.panY` (clamped so canvas edge never pulls past stage center).
   - 1-finger drag on `#display-stage` pans smoothly (`transition: none` during active drag).
   - `applyDisplayTransform` outputs `translate3d(${panX}px, ${panY}px, 0) scale(${sx}, ${sy})`.
   - Double-tap or `Reset zoom` (`0` key) resets `zoom = 1.0, panX = 0, panY = 0`.
3. **Fit vs Fill toggle (`state.fitMode`):**
   - Toggle `object-fit: contain` (see entire Mac desktop) vs `object-fit: cover` (fill wide phone landscape edge-to-edge).

- [ ] **Step 1:** Add `acquireWakeLock()` / `releaseWakeLock()` and hook into fullscreen & `visibilitychange`.
- [ ] **Step 2:** Add `panX`, `panY` clamping + 1-finger drag panning on `#display-stage` when zoomed.
- [ ] **Step 3:** Add `Fit / Fill` toggle button wired to `#display-canvas` class `.is-cover`.

---

### Task 3: Fullscreen Quick-Action Dock & Standalone PWA Tip (`web-client/index.html` + `app.js`)

**Files:**
- Modify: `web-client/index.html`
- Modify: `web-client/app.js`
- Modify: `web-client/styles.css`

**Behavior Spec:**
1. **Inline Fullscreen Quick-Controls (bottom-center translucent pill inside `#display-stage`):**
   - Shown only when fullscreen is active (and follows the same 3 s HUD auto-hide).
   - Contains 3 tiny high-value actions so users don't exit landscape fullscreen constantly: **Tap/Click**, **Right-click**, and **Exit**.
2. **Persisted Preferences (`localStorage` key `slatelink_prefs`):**
   - Save & restore: `fitMode`, `loupeEnabled`, `palmReject`, `lastSurface`, `dismissedInstallHint`.
3. **Non-intrusive Standalone Tip (Pairing / Workspace footer, dismissible):**
   - Shown **only** on mobile browsers not already running in `standalone` display mode (`!window.matchMedia('(display-mode: standalone)').matches`).
   - Short 1-line copy: *"Tip: Add to Home Screen for fullscreen without browser bars."* + `Dismiss`.

- [ ] **Step 1:** Add translucent fullscreen quick bar inside `#display-stage` (hidden outside fullscreen).
- [ ] **Step 2:** Persist & restore user prefs on load (`slatelink_prefs`).
- [ ] **Step 3:** Add dismissible standalone PWA install tip for non-standalone mobile sessions.

---

### Task 4: Native macOS Companion App UX Upgrades (`mac-shell/`)

**Files:**
- Modify: `mac-shell/Sources/SlateLinkApp/MenuBarView.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/SettingsView.swift`
- Modify: `mac-shell/Sources/SlateLinkApp/Bridge.swift`

**Improvements:**
1. **Live Streaming Health Pill in `MenuBarView`:**
   - Replace generic green dot with clear status text: `"Waiting for device"` / `"Live · 2 devices"` / `"Demo preview (grant Screen)"`.
   - Show `"USB-Only requires relaunch"` warning banner when `bind_mode` changed since startup so users aren't confused when the old socket stays bound.
2. **One-Click "Relaunch SlateLink" after Screen Recording Permission:**
   - Add a `Relaunch now` button beside the Screen Recording hint (uses `NSWorkspace.shared.openApplication` + `terminate`) so users don't have to manually quit & reopen.
3. **Copy Diagnostics Button in `SettingsView`:**
   - Copies a concise local-only JSON/text summary (host IP, bind mode, virtual display probe, Screen/AX status, capture backend, RSS, VPN/AP-isolation hint) to macOS clipboard for quick troubleshooting.
4. **Pause Sharing Toggle (Privacy Kill-Switch):**
   - Easy toggle in `MenuBarView` (or Settings) to temporarily show a blank/paused frame without revoking paired devices.

- [ ] **Step 1:** Add `relaunchApp()` and `copyDiagnostics()` and `bindModeRestartNeeded` flag to `SlateLinkBridge`.
- [ ] **Step 2:** Update `MenuBarView.swift` with clear live status text, bind-mode restart hint, and `Relaunch now` button.
- [ ] **Step 3:** Add `Copy Diagnostics` button and cleaner status grouping in `SettingsView.swift`.

---

### Task 5: End-to-End Verification

- [ ] **Step 1:** Run `node --check web-client/app.js` and `cargo test --offline`.
- [ ] **Step 2:** Run `./scripts/build-app.sh` (verifies Rust + Swift release builds and signs `dist/SlateLink.app`).
- [ ] **Step 3:** Test in headless Chrome across `1440×900`, `390×844` (portrait), and `844×390` (landscape):
  - Verify Display & Touch fullscreen enter/exit, `Rotate 90°` layout swap, `Fit / Fill`, zoomed pan, HUD auto-hide, and `0` console errors.
- [ ] **Step 4:** Verify `Rotate 90°` coordinate inverse-mapping with a unit test or injected pointer event check.
- [ ] **Step 5:** Run `./scripts/verify-e2e.sh` and clean up `~/Downloads/SlateLink/evil-note.txt`.
