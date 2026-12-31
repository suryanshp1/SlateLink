use crate::config::DisplayPlacement;
use png::{BitDepth, ColorType, Encoder};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualDisplayProbe {
    pub supported: bool,
    pub classes_found: Vec<String>,
    pub classes_missing: Vec<String>,
    pub selectors_ok: bool,
    pub fallback_mode: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureWindowInfo {
    pub id: String,
    pub window_id: u32,
    pub app_name: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayBoundsRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplaySummary {
    pub id: String,
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub scale: u8,
    pub is_virtual: bool,
    pub placement: Option<DisplayPlacement>,
}

/// Defensively probes CoreGraphics's private Objective-C virtual display classes
/// at startup before allocating anything so future macOS renames never crash SlateLink.
pub fn probe_virtual_display_classes() -> VirtualDisplayProbe {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn objc_getClass(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
            fn sel_registerName(str: *const std::ffi::c_char) -> *mut std::ffi::c_void;
            fn class_getInstanceMethod(
                cls: *mut std::ffi::c_void,
                name: *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void;
        }

        let required_classes = [
            "CGVirtualDisplayDescriptor",
            "CGVirtualDisplay",
            "CGVirtualDisplaySettings",
            "CGVirtualDisplayMode",
        ];
        let mut found = Vec::new();
        let mut missing = Vec::new();
        let mut selectors_ok = true;

        for cls_name in required_classes {
            let c_name = std::ffi::CString::new(cls_name).unwrap();
            let cls = unsafe { objc_getClass(c_name.as_ptr()) };
            if cls.is_null() {
                missing.push(cls_name.to_string());
                selectors_ok = false;
            } else {
                found.push(cls_name.to_string());
            }
        }

        if selectors_ok {
            let checks = [
                ("CGVirtualDisplaySettings", "setHiDPI:"),
                ("CGVirtualDisplaySettings", "setModes:"),
                ("CGVirtualDisplayMode", "initWithWidth:height:refreshRate:"),
                ("CGVirtualDisplay", "applySettings:"),
                ("CGVirtualDisplayDescriptor", "setName:"),
            ];
            for (cls_name, sel_name) in checks {
                let c_cls = std::ffi::CString::new(cls_name).unwrap();
                let c_sel = std::ffi::CString::new(sel_name).unwrap();
                let cls = unsafe { objc_getClass(c_cls.as_ptr()) };
                let sel = unsafe { sel_registerName(c_sel.as_ptr()) };
                if cls.is_null() || unsafe { class_getInstanceMethod(cls, sel) }.is_null() {
                    selectors_ok = false;
                }
            }
        }

        let supported = missing.is_empty() && selectors_ok;
        VirtualDisplayProbe {
            supported,
            classes_found: found,
            classes_missing: missing,
            selectors_ok,
            fallback_mode: "Mirror / Window / Trackpad".to_string(),
            note: if supported {
                "All 4 CGVirtualDisplay classes and required HiDPI selectors verified at runtime."
                    .to_string()
            } else {
                "Private CGVirtualDisplay classes or selectors unavailable; degraded cleanly to Mirror, Window, and Trackpad modes."
                    .to_string()
            },
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        VirtualDisplayProbe {
            supported: false,
            classes_found: Vec::new(),
            classes_missing: vec!["CGVirtualDisplay".to_string()],
            selectors_ok: false,
            fallback_mode: "Synthetic preview".to_string(),
            note: "Non-macOS target; virtual displays disabled.".to_string(),
        }
    }
}

/// Returns the global CoreGraphics origin/size of the requested display target (`main` or `virtual:<id>`).
pub fn resolve_display_bounds(target_display_id: Option<u32>) -> DisplayBoundsRect {
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGPoint {
            x: f64,
            y: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGSize {
            width: f64,
            height: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGRect {
            origin: CGPoint,
            size: CGSize,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGMainDisplayID() -> u32;
            fn CGDisplayBounds(display: u32) -> CGRect;
        }
        let id = target_display_id.unwrap_or_else(|| unsafe { CGMainDisplayID() });
        let r = unsafe { CGDisplayBounds(id) };
        if r.size.width > 1.0 && r.size.height > 1.0 {
            return DisplayBoundsRect {
                x: r.origin.x,
                y: r.origin.y,
                width: r.size.width,
                height: r.size.height,
            };
        }
    }
    DisplayBoundsRect {
        x: 0.0,
        y: 0.0,
        width: 1440.0,
        height: 900.0,
    }
}

/// Fast non-cryptographic 64-bit FNV-1a hash for hot-path frame deduplication.
/// Avoids SHA-256 overhead under locks at 60 fps.
#[inline]
fn fast_frame_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    // Hash length first so frames differing only in trailing bytes diverge immediately.
    for b in (bytes.len() as u64).to_le_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes(chunk.try_into().unwrap());
        hash ^= word;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    for &b in chunks.remainder() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Detects when the captured frame has settled unchanged for `sharpen_delay` (default 150 ms)
/// so the host emits one lossless 4:4:4 PNG sharpen pass, then gates idle frames to 0 fps.
pub struct StaticFrameDetector {
    last_hash: Option<u64>,
    last_is_png: bool,
    settled_since: Option<Instant>,
    sharpen_emitted_for_current: bool,
    pub sharpen_delay: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAction {
    /// Pixel content changed: emit live frame immediately.
    EmitLive,
    /// Pixels unchanged >= sharpen_delay and sharp tile not sent yet: emit lossless 4:4:4 PNG.
    EmitStaticSharpen,
    /// Pixels unchanged and already sharpened: suppress packet (0 fps idle power overhead!).
    SuppressIdle,
}

impl StaticFrameDetector {
    pub fn new(sharpen_delay_ms: u64) -> Self {
        Self {
            last_hash: None,
            last_is_png: false,
            settled_since: None,
            sharpen_emitted_for_current: false,
            sharpen_delay: Duration::from_millis(sharpen_delay_ms),
        }
    }

    pub fn observe(
        &mut self,
        frame_bytes: &[u8],
        now: Instant,
        sharpen_enabled: bool,
    ) -> FrameAction {
        self.observe_with_format(frame_bytes, now, sharpen_enabled, false)
    }

    /// Format-aware frame observation: prevents a debounced 4:4:4 PNG sharpen frame arriving
    /// after a live JPEG from being misclassified as new live motion.
    pub fn observe_with_format(
        &mut self,
        frame_bytes: &[u8],
        now: Instant,
        sharpen_enabled: bool,
        is_png: bool,
    ) -> FrameAction {
        let hash = fast_frame_hash(frame_bytes);

        if is_png && !self.last_is_png && self.last_hash.is_some() {
            if !sharpen_enabled {
                return FrameAction::SuppressIdle;
            }
            if !self.sharpen_emitted_for_current {
                self.sharpen_emitted_for_current = true;
                self.last_is_png = true;
                self.last_hash = Some(hash);
                return FrameAction::EmitStaticSharpen;
            }
            return FrameAction::SuppressIdle;
        }

        if self.last_hash != Some(hash) || self.last_is_png != is_png {
            self.last_hash = Some(hash);
            self.last_is_png = is_png;
            self.settled_since = Some(now);
            self.sharpen_emitted_for_current = false;
            return FrameAction::EmitLive;
        }

        if sharpen_enabled && !self.sharpen_emitted_for_current {
            if let Some(since) = self.settled_since {
                if now.duration_since(since) >= self.sharpen_delay {
                    self.sharpen_emitted_for_current = true;
                    return FrameAction::EmitStaticSharpen;
                }
            }
        }

        FrameAction::SuppressIdle
    }
}

/// Renders a crisp, high-legibility synthetic Mac workspace PNG frame for headless mode
/// or before Screen Recording permission is granted, so UI & text clarity can be tested immediately.
pub fn render_synthetic_workspace_png(
    width: u32,
    height: u32,
    tick: u64,
    active_app: &str,
    cursor_x: f64,
    cursor_y: f64,
    sharp_mode: bool,
) -> Vec<u8> {
    let w = width.clamp(320, 1280) as usize;
    let h = height.clamp(200, 720) as usize;
    let mut rgba = vec![0u8; w * h * 4];

    // Graphite/slate clean macOS workspace backdrop (matches Taste palette)
    let bg_r: u8 = 236;
    let bg_g: u8 = 239;
    let bg_b: u8 = 243;

    let cx = (cursor_x.clamp(0.0, 1.0) * (w - 1) as f64) as isize;
    let cy = (cursor_y.clamp(0.0, 1.0) * (h - 1) as f64) as isize;

    // Animated subtle sweep bar showing live frame transport without flicker
    let pulse_x = ((tick * 14) % w as u64) as usize;

    for y in 0..h {
        let is_menubar = y < 28;
        let is_dock = y > h - 42;
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let (mut r, mut g, mut b) = if is_menubar {
                (24, 28, 33)
            } else if is_dock {
                (220, 225, 232)
            } else {
                // Main IDE-like window panel
                let in_win = x >= 48 && x < w - 48 && y >= 54 && y < h - 68;
                if in_win {
                    if y < 86 {
                        (33, 39, 46) // window header
                    } else if x < 210 {
                        (242, 245, 248) // sidebar
                    } else {
                        (255, 255, 255) // editor surface
                    }
                } else {
                    (bg_r, bg_g, bg_b)
                }
            };

            // Window crisp border
            if (x == 48 || x == w - 49) && y >= 54 && y < h - 68 {
                r = 196;
                g = 204;
                b = 214;
            }
            if (y == 54 || y == h - 69) && x >= 48 && x < w - 48 {
                r = 196;
                g = 204;
                b = 214;
            }

            // Crisp simulated code lines for testing 4:4:4 text legibility
            if x >= 236 && x < w - 90 && y >= 112 && y < h - 94 {
                let row = (y - 112) % 22;
                let line_idx = (y - 112) / 22;
                let line_len = 140 + ((line_idx * 73) % (w.saturating_sub(360).max(80)));
                if row < 7 && x < 236 + line_len {
                    if line_idx % 4 == 0 && x < 292 {
                        r = 26;
                        g = 95;
                        b = 180;
                    } else if line_idx % 3 == 0 && x < 318 {
                        r = 19;
                        g = 115;
                        b = 82;
                    } else {
                        r = if sharp_mode { 20 } else { 52 };
                        g = if sharp_mode { 24 } else { 58 };
                        b = if sharp_mode { 28 } else { 66 };
                    }
                }
            }

            // Sidebar items
            if (68..190).contains(&x) && y >= 106 && y < h - 100 {
                let row = (y - 106) % 28;
                let item = (y - 106) / 28;
                if row < 10 && x < 130 + ((item * 29) % 52) {
                    if item == 1 {
                        r = 26;
                        g = 95;
                        b = 180;
                    } else {
                        r = 104;
                        g = 114;
                        b = 128;
                    }
                }
            }

            // Subtle traffic light dots
            if (65..=75).contains(&y) {
                let dx1 = (x as isize - 68).abs();
                let dx2 = (x as isize - 86).abs();
                let dx3 = (x as isize - 104).abs();
                let dy = (y as isize - 70).abs();
                if dx1 * dx1 + dy * dy <= 25 {
                    r = 214;
                    g = 79;
                    b = 69;
                } else if dx2 * dx2 + dy * dy <= 25 {
                    r = 217;
                    g = 160;
                    b = 43;
                } else if dx3 * dx3 + dy * dy <= 25 {
                    r = 46;
                    g = 158;
                    b = 98;
                }
            }

            // Dock icons
            if y > h - 34 && y < h - 10 {
                let dock_start = w / 2 - 120;
                if x >= dock_start && x < dock_start + 240 {
                    let local = (x - dock_start) % 40;
                    if local < 24 {
                        r = 40;
                        g = 50;
                        b = 62;
                    }
                }
            }

            // Live heartbeat indicator strip in menubar
            if (25..28).contains(&y) && x >= pulse_x && x < pulse_x + 48 {
                r = 35;
                g = 132;
                b = 204;
            }

            // Mode accent dot in top right of menubar (sharp 4:4:4 vs live)
            if (10..=18).contains(&y) && x >= w - 28 && x <= w - 20 {
                if sharp_mode {
                    r = 34;
                    g = 160;
                    b = 107;
                } else {
                    r = 230;
                    g = 162;
                    b = 60;
                }
            }

            // Active app hint bar in sidebar header
            if !active_app.is_empty() && (66..74).contains(&y) && (132..232).contains(&x) {
                r = 212;
                g = 220;
                b = 230;
            }

            // Pointer cursor marker
            let dx = x as isize - cx;
            let dy = y as isize - cy;
            if dx >= 0
                && dy >= 0
                && dx <= 14
                && dy <= 14
                && dx + dy <= 16
                && (dx <= 2 || dy <= 2 || (dx - dy).abs() <= 2)
            {
                r = 14;
                g = 17;
                b = 22;
            }

            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }

    let mut out = Vec::with_capacity(64 * 1024);
    {
        let mut encoder = Encoder::new(Cursor::new(&mut out), w as u32, h as u32);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&rgba);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_frame_detector_emits_live_then_sharpen_then_suppresses() {
        let mut det = StaticFrameDetector::new(150);
        let t0 = Instant::now();
        assert_eq!(det.observe(b"frame-a", t0, true), FrameAction::EmitLive);
        assert_eq!(
            det.observe(b"frame-a", t0 + Duration::from_millis(80), true),
            FrameAction::SuppressIdle
        );
        assert_eq!(
            det.observe(b"frame-a", t0 + Duration::from_millis(160), true),
            FrameAction::EmitStaticSharpen
        );
        assert_eq!(
            det.observe(b"frame-a", t0 + Duration::from_millis(400), true),
            FrameAction::SuppressIdle
        );
        assert_eq!(
            det.observe(b"frame-b", t0 + Duration::from_millis(420), true),
            FrameAction::EmitLive
        );
    }

    #[test]
    fn static_frame_detector_classifies_followup_png_as_sharpen() {
        let mut det = StaticFrameDetector::new(150);
        let t0 = Instant::now();
        assert_eq!(
            det.observe_with_format(b"jpeg-bytes", t0, true, false),
            FrameAction::EmitLive
        );
        assert_eq!(
            det.observe_with_format(b"png-bytes", t0 + Duration::from_millis(150), true, true),
            FrameAction::EmitStaticSharpen
        );
        assert_eq!(
            det.observe_with_format(b"png-bytes", t0 + Duration::from_millis(300), true, true),
            FrameAction::SuppressIdle
        );
        assert_eq!(
            det.observe_with_format(b"jpeg-next", t0 + Duration::from_millis(400), true, false),
            FrameAction::EmitLive
        );
    }

    #[test]
    fn synthetic_png_renders_valid_signature() {
        let png = render_synthetic_workspace_png(640, 360, 1, "Terminal", 0.5, 0.5, true);
        assert!(png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
    }
}
