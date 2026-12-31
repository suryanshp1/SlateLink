# Smartphone UX Upgrades (4"–7.5" Screens) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Transform SlateLink's zero-install browser companion into a best-in-class remote Mac experience on 4"–7.5" smartphones (320 px iPhone SE through 7.5" foldables).

**Architecture:** All changes live in `web-client/` (`index.html`, `styles.css`, `app.js`) with automated coverage in `tests/input-mapper.test.mjs`, then get embedded into `slatelink-core` via release rebuild + `dist/SlateLink.app` + DMG.

**Tech Stack:** Vanilla ES6, CSS Media Queries & Safe-Area Insets, `window.visualViewport` API, HTML5 Canvas (`2.5×` live magnifying loupe), Pointer Events, `navigator.vibrate`.

---

### Task 1: Markup (`web-client/index.html`)
- Replace hollow `#touch-loupe` dot with a real `96×96` `#loupe-canvas` + hairline crosshair.
- Add `#btn-quick-zoom` (`1×` / `2.2×`) floating pill and `#btn-dock-collapse` mini chevron for small landscape screens.
- Add **Portrait Split Trackpad** panel (`#split-trackpad`) below the live canvas with dedicated **Left Click**, **Right Click**, **Drag Lock**, and **Quick Keys** (`Esc`, `⌘`, `Tab`, `⏎`).
- Add `#btn-more-split` toggle inside `#more-menu` to toggle Split Trackpad on/off anytime.
- Add a `.sheet-handle` grab bar inside every `.warm-sheet` for native bottom-sheet ergonomics on phones.

### Task 2: Responsive Small-Screen CSS (`web-client/styles.css`)
- **iOS Auto-Zoom Fix:** Force `font-size: 16px` (`1rem`) on all inputs/selects/textareas under `@media (pointer: coarse)` and `@media (max-width: 780px)`.
- **4"–7.5" Safe-Area & 44px Targets:** Keep `.kb-key` and `.dock-btn` hit areas ≥ `44×44 px` on touch devices; compress `.pill-dock` cleanly at `≤380px` width so it never overflows 320 px iPhone SE.
- **Thumb-Zone Bottom Sheets:** At `@media (max-width: 640px)`, dock `.warm-sheet` to the bottom edge with rounded top corners, grab handle, and safe-area bottom padding.
- **Portrait Split Trackpad & Live Loupe Lens:** Style `#split-trackpad` (occupies comfortable lower thumb zone when active in portrait), `.touch-loupe` (`96×96` crisp circular lens with subtle orange rim and center crosshair), `#btn-quick-zoom`, and collapsed dock state.
- **Landscape Phone / Foldable Breakpoints:** Keep notch/Dynamic Island safe via `env(safe-area-inset-left/right)` and optimize spacing for `≤480px` height landscape and `540–780px` foldables.

### Task 3: Phone UX Logic (`web-client/app.js`)
- **`window.visualViewport` sync:** Dynamically resize `.live-workspace` height/offsetTop so iOS Safari's soft keyboard compresses the canvas cleanly without hiding `#kb-drawer` (leaves `position: fixed` sheets untouched).
- **Real `2.5×` Pixel-Magnifying Loupe:** Redraw `#loupe-canvas` from `#screen-canvas` (throttled via `rAF`, crisp pixel crosshair, offset `-64px` above finger/pen).
- **Portrait Split Trackpad + Drag Lock + Haptics:** Full relative trackpad glide, 2-finger scroll with momentum, 3-finger swipes, dedicated Left/Right/Drag-Lock buttons, quick `Esc`/`⌘`/`Tab`/`⏎` keys, and guarded `navigator.vibrate?.(ms)` haptics.
- **Smart Zoom (`1× ↔ 2.2×`) + Cursor-Follow Hint:** One-tap `#btn-quick-zoom` toggle; pans smoothly inside bounds and updates label (`1×` / `2×`).
- **Auto-Default for Phones:** On first visit (`!savedPrefs`), detect phone-sized screens (`min(screen.width, screen.height) <= 500`) and default cleanly to `trackpad` mode + offer Split Trackpad in portrait; keep tablets on `touch`.
- **Foldable/Landscape Auto-Collapse:** Let users collapse the pill dock to a tiny translucent handle pill to reclaim vertical height on 4"–6.7" landscape screens.

### Task 4: Verification & Rebuild
- Add Node unit tests for phone UX wiring + viewport/loupe helpers in `tests/input-mapper.test.mjs`.
- Run `node --check web-client/app.js`, `node --test tests/input-mapper.test.mjs`, `./scripts/build-app.sh`, `./scripts/package-dmg.sh`, and `./scripts/verify-e2e.sh`.
