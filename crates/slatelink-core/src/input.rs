use crate::cache::TtlCache;
use crate::display::DisplayBoundsRect;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Strategy interface decoupling OS event injection from cursor/watchdog state management,
/// enabling deterministic unit testing without macOS Accessibility permissions.
pub trait InputBackend: Send + Sync {
    fn current_cursor_location(&self) -> Option<(f64, f64)>;
    fn post_with_bounds(
        &self,
        event: &InputEvent,
        cursor: &CursorState,
        bounds: &DisplayBoundsRect,
    ) -> bool;
}

/// Synthesizes an explicit pen-up / pressure-zero / proximity-exit release event
/// when the background stylus watchdog detects a dropped stroke.
pub fn release_stuck_stylus_os(cursor: &CursorState, bounds: &DisplayBoundsRect) -> bool {
    let up_event = InputEvent {
        kind: InputActionKind::StylusUp,
        x: cursor.x_norm,
        y: cursor.y_norm,
        dx: 0.0,
        dy: 0.0,
        pressure: 0.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        twist: 0.0,
        button: 0,
        is_eraser: false,
        in_proximity: false,
        target_display_id: None,
        momentum_phase: 0,
        gesture_name: None,
        key: None,
        text: None,
        modifiers: Vec::new(),
    };
    DefaultInputBackend.post_with_bounds(&up_event, cursor, bounds)
}

pub struct DefaultInputBackend;

impl InputBackend for DefaultInputBackend {
    fn current_cursor_location(&self) -> Option<(f64, f64)> {
        #[cfg(target_os = "macos")]
        {
            macos_cgevent::current_cursor_location()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    fn post_with_bounds(
        &self,
        event: &InputEvent,
        cursor: &CursorState,
        bounds: &DisplayBoundsRect,
    ) -> bool {
        #[cfg(target_os = "macos")]
        {
            macos_cgevent::post_with_bounds(event, cursor, bounds)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (event, cursor, bounds);
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputActionKind {
    PointerMoveRelative,
    PointerMoveAbsolute,
    PointerDown,
    PointerUp,
    Click,
    RightClick,
    DoubleClick,
    Scroll,
    Pinch,
    Gesture,
    StylusMove,
    StylusDown,
    StylusUp,
    KeyDown,
    KeyUp,
    KeyPress,
    Text,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputEvent {
    pub kind: InputActionKind,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
    #[serde(default)]
    pub pressure: f32,
    #[serde(default)]
    pub tilt_x: f32,
    #[serde(default)]
    pub tilt_y: f32,
    #[serde(default)]
    pub twist: f32,
    #[serde(default)]
    pub button: u8,
    #[serde(default)]
    pub is_eraser: bool,
    #[serde(default)]
    pub in_proximity: bool,
    #[serde(default)]
    pub target_display_id: Option<u32>,
    #[serde(default)]
    pub momentum_phase: u8,
    #[serde(default)]
    pub gesture_name: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub modifiers: Vec<String>,
}

/// Prevents the VirtualTablet stuck-drawing-on-hover bug by tracking stylus/mouse press state
/// and emitting an explicit pressure=0.0 release if no packet arrives within `timeout` (100 ms).
#[derive(Debug, Clone)]
pub struct StylusWatchdog {
    pub pressed: bool,
    pub last_event: Option<Instant>,
    pub timeout: Duration,
    pub auto_releases: u64,
    pub last_pressure: f32,
}

impl StylusWatchdog {
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            pressed: false,
            last_event: None,
            timeout: Duration::from_millis(timeout_ms),
            auto_releases: 0,
            last_pressure: 0.0,
        }
    }

    pub fn record_down(&mut self, pressure: f32, now: Instant) {
        self.pressed = true;
        self.last_pressure = pressure.clamp(0.0, 1.0);
        self.last_event = Some(now);
    }

    pub fn record_move(&mut self, pressure: f32, now: Instant) {
        if pressure <= 0.001 && self.pressed {
            self.pressed = false;
            self.last_pressure = 0.0;
        } else {
            self.last_pressure = pressure.clamp(0.0, 1.0);
        }
        self.last_event = Some(now);
    }

    pub fn record_up(&mut self, now: Instant) {
        self.pressed = false;
        self.last_pressure = 0.0;
        self.last_event = Some(now);
    }

    /// Returns `true` when the watchdog fires a safety pen-up / pressure-zero release.
    pub fn check_timeout(&mut self, now: Instant) -> bool {
        if self.pressed {
            if let Some(last) = self.last_event {
                if now.duration_since(last) >= self.timeout {
                    self.pressed = false;
                    self.last_pressure = 0.0;
                    self.auto_releases += 1;
                    self.last_event = Some(now);
                    return true;
                }
            }
        }
        false
    }
}

/// Applies macOS-inspired nonlinear acceleration to raw relative trackpad deltas.
pub fn accelerate_trackpad_delta(dx: f64, dy: f64, sensitivity: f64) -> (f64, f64) {
    let mag = (dx * dx + dy * dy).sqrt();
    if mag < f64::EPSILON {
        return (0.0, 0.0);
    }
    let gain = (0.85 + 0.22 * mag.powf(0.55)).clamp(0.85, 3.6) * sensitivity.clamp(0.4, 3.0);
    (dx * gain, dy * gain)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CursorState {
    pub x_norm: f64,
    pub y_norm: f64,
    pub pressed: bool,
    pub pressure: f32,
}

impl Default for CursorState {
    fn default() -> Self {
        Self {
            x_norm: 0.5,
            y_norm: 0.5,
            pressed: false,
            pressure: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputInjectionResult {
    pub applied_os: bool,
    pub watchdog_auto_released: bool,
    pub accessibility_trusted: bool,
    pub note: Option<String>,
}

pub fn check_accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        unsafe { AXIsProcessTrusted() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[derive(Debug, Clone)]
pub struct InputRuntimeCache {
    accessibility: TtlCache<bool>,
    bounds_display_id: Option<u32>,
    bounds: TtlCache<DisplayBoundsRect>,
}

impl Default for InputRuntimeCache {
    fn default() -> Self {
        Self {
            accessibility: TtlCache::with_initial(false, Duration::from_secs(2)),
            bounds_display_id: None,
            bounds: TtlCache::with_initial(
                DisplayBoundsRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1440.0,
                    height: 900.0,
                },
                Duration::from_secs(1),
            ),
        }
    }
}

impl InputRuntimeCache {
    pub fn accessibility_trusted(&mut self, now: Instant) -> bool {
        *self
            .accessibility
            .get_or_refresh(now, check_accessibility_trusted)
    }

    pub fn display_bounds(
        &mut self,
        target_display_id: Option<u32>,
        now: Instant,
    ) -> DisplayBoundsRect {
        if self.bounds_display_id != target_display_id {
            self.bounds.invalidate();
            self.bounds_display_id = target_display_id;
        }
        self.bounds
            .get_or_refresh(now, || {
                crate::display::resolve_display_bounds(target_display_id)
            })
            .clone()
    }
}

/// Injects events via CoreGraphics CGEvent APIs using cached TCC & display bounds lookups
/// so 120-240 Hz trackpad/stylus streams avoid repeated IPC calls under the state lock.
pub fn inject_macos_event_cached(
    event: &InputEvent,
    cursor: &mut CursorState,
    watchdog: &mut StylusWatchdog,
    cache: &mut InputRuntimeCache,
    allow_os_injection: bool,
) -> InputInjectionResult {
    let now = Instant::now();
    let trusted = cache.accessibility_trusted(now);
    let bounds = cache.display_bounds(event.target_display_id, now);
    inject_event_with_backend(
        event,
        cursor,
        watchdog,
        allow_os_injection,
        trusted,
        &bounds,
        now,
        &DefaultInputBackend,
    )
}

/// Injects events via CoreGraphics CGEvent APIs when Accessibility permission is granted.
/// Never panics or crashes if unprivileged; always updates virtual cursor state for preview.
pub fn inject_macos_event(
    event: &InputEvent,
    cursor: &mut CursorState,
    watchdog: &mut StylusWatchdog,
    allow_os_injection: bool,
) -> InputInjectionResult {
    let now = Instant::now();
    let trusted = check_accessibility_trusted();
    let bounds = crate::display::resolve_display_bounds(event.target_display_id);
    inject_event_with_backend(
        event,
        cursor,
        watchdog,
        allow_os_injection,
        trusted,
        &bounds,
        now,
        &DefaultInputBackend,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn inject_event_with_backend(
    event: &InputEvent,
    cursor: &mut CursorState,
    watchdog: &mut StylusWatchdog,
    allow_os_injection: bool,
    trusted: bool,
    bounds: &DisplayBoundsRect,
    now: Instant,
    backend: &dyn InputBackend,
) -> InputInjectionResult {
    let auto_released = watchdog.check_timeout(now);

    match event.kind {
        InputActionKind::PointerMoveAbsolute | InputActionKind::StylusMove => {
            cursor.x_norm = event.x.clamp(0.0, 1.0);
            cursor.y_norm = event.y.clamp(0.0, 1.0);
            if matches!(event.kind, InputActionKind::StylusMove) {
                watchdog.record_move(event.pressure, now);
                cursor.pressure = watchdog.last_pressure;
                cursor.pressed = watchdog.pressed;
            }
        }
        InputActionKind::PointerMoveRelative => {
            if let Some((lx, ly)) = backend.current_cursor_location() {
                if bounds.width > 1.0 && bounds.height > 1.0 {
                    cursor.x_norm = ((lx - bounds.x) / bounds.width).clamp(0.0, 1.0);
                    cursor.y_norm = ((ly - bounds.y) / bounds.height).clamp(0.0, 1.0);
                }
            }
            let (adx, ady) = accelerate_trackpad_delta(event.dx, event.dy, 1.0);
            let w = bounds.width.max(1.0);
            let h = bounds.height.max(1.0);
            cursor.x_norm = (cursor.x_norm + adx / w).clamp(0.0, 1.0);
            cursor.y_norm = (cursor.y_norm + ady / h).clamp(0.0, 1.0);
        }
        InputActionKind::PointerDown | InputActionKind::StylusDown => {
            if event.x > 0.0 || event.y > 0.0 {
                cursor.x_norm = event.x.clamp(0.0, 1.0);
                cursor.y_norm = event.y.clamp(0.0, 1.0);
            }
            let p = if event.pressure > 0.0 {
                event.pressure
            } else {
                1.0
            };
            watchdog.record_down(p, now);
            cursor.pressed = true;
            cursor.pressure = watchdog.last_pressure;
        }
        InputActionKind::PointerUp | InputActionKind::StylusUp => {
            watchdog.record_up(now);
            cursor.pressed = false;
            cursor.pressure = 0.0;
        }
        _ => {}
    }

    if !allow_os_injection {
        return InputInjectionResult {
            applied_os: false,
            watchdog_auto_released: auto_released,
            accessibility_trusted: trusted,
            note: Some("OS input injection disabled in settings".to_string()),
        };
    }

    if !trusted {
        return InputInjectionResult {
            applied_os: false,
            watchdog_auto_released: auto_released,
            accessibility_trusted: false,
            note: Some(
                "Grant Accessibility permission in System Settings to control macOS.".to_string(),
            ),
        };
    }

    let applied = backend.post_with_bounds(event, cursor, bounds);

    InputInjectionResult {
        applied_os: applied,
        watchdog_auto_released: auto_released,
        accessibility_trusted: trusted,
        note: None,
    }
}

#[cfg(target_os = "macos")]
mod macos_cgevent {
    use super::{CursorState, InputActionKind, InputEvent};
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            mouse_cursor_position: CGPoint,
            mouse_button: u32,
        ) -> *mut c_void;
        fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            wheel2: i32,
        ) -> *mut c_void;
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
        fn CGEventSetDoubleValueField(event: *mut c_void, field: u32, value: f64);
        fn CGEventKeyboardSetUnicodeString(
            event: *mut c_void,
            string_length: usize,
            unicode_string: *const u16,
        );
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    const K_CG_HID_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_LEFT_DOWN: u32 = 1;
    const K_CG_EVENT_LEFT_UP: u32 = 2;
    const K_CG_EVENT_RIGHT_DOWN: u32 = 3;
    const K_CG_EVENT_RIGHT_UP: u32 = 4;
    const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    const K_CG_EVENT_LEFT_DRAGGED: u32 = 6;
    const K_CG_SCROLL_UNIT_PIXEL: u32 = 0;
    const K_CG_SCROLL_MOMENTUM_PHASE_FIELD: u32 = 123;
    const K_CG_TABLET_PRESSURE_FIELD: u32 = 18;
    const K_CG_TABLET_TILT_X_FIELD: u32 = 19;
    const K_CG_TABLET_TILT_Y_FIELD: u32 = 20;
    const K_CG_TABLET_ROTATION_FIELD: u32 = 22;
    const K_CG_TABLET_POINTER_TYPE_FIELD: u32 = 29; // 1=pen, 2=cursor, 3=eraser
    const K_CG_TABLET_PROXIMITY_ENTERING: u32 = 31;
    const K_CG_EVENT_SUBTYPE_FIELD: u32 = 99;
    const K_CG_EVENT_SUBTYPE_TABLET_POINT: i64 = 1;
    const K_CG_EVENT_SUBTYPE_TABLET_PROXIMITY: i64 = 2;
    const K_CG_MOUSE_CLICK_STATE: u32 = 1;

    pub fn current_cursor_location() -> Option<(f64, f64)> {
        unsafe {
            let ev = CGEventCreate(std::ptr::null());
            if ev.is_null() {
                return None;
            }
            let pt = CGEventGetLocation(ev);
            CFRelease(ev);
            if pt.x.is_finite() && pt.y.is_finite() {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }

    pub fn post_with_bounds(
        event: &InputEvent,
        cursor: &CursorState,
        bounds: &crate::display::DisplayBoundsRect,
    ) -> bool {
        unsafe {
            let pt = CGPoint {
                x: bounds.x + cursor.x_norm.clamp(0.0, 1.0) * bounds.width,
                y: bounds.y + cursor.y_norm.clamp(0.0, 1.0) * bounds.height,
            };

            match event.kind {
                InputActionKind::PointerMoveRelative | InputActionKind::PointerMoveAbsolute => {
                    let kind = if cursor.pressed {
                        K_CG_EVENT_LEFT_DRAGGED
                    } else {
                        K_CG_EVENT_MOUSE_MOVED
                    };
                    let ev = CGEventCreateMouseEvent(std::ptr::null(), kind, pt, 0);
                    post_and_release(ev);
                    true
                }
                InputActionKind::StylusMove => {
                    let kind = if cursor.pressed {
                        K_CG_EVENT_LEFT_DRAGGED
                    } else {
                        K_CG_EVENT_MOUSE_MOVED
                    };
                    let ev = CGEventCreateMouseEvent(std::ptr::null(), kind, pt, 0);
                    if !ev.is_null() {
                        CGEventSetIntegerValueField(
                            ev,
                            K_CG_EVENT_SUBTYPE_FIELD,
                            K_CG_EVENT_SUBTYPE_TABLET_POINT,
                        );
                        CGEventSetIntegerValueField(
                            ev,
                            K_CG_TABLET_POINTER_TYPE_FIELD,
                            if event.is_eraser { 3 } else { 1 },
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_PRESSURE_FIELD,
                            event.pressure.clamp(0.0, 1.0) as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_TILT_X_FIELD,
                            event.tilt_x as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_TILT_Y_FIELD,
                            event.tilt_y as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_ROTATION_FIELD,
                            event.twist as f64,
                        );
                        post_and_release(ev);
                    }
                    true
                }
                InputActionKind::PointerDown | InputActionKind::StylusDown => {
                    let ev = CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_DOWN, pt, 0);
                    if !ev.is_null() && matches!(event.kind, InputActionKind::StylusDown) {
                        CGEventSetIntegerValueField(
                            ev,
                            K_CG_EVENT_SUBTYPE_FIELD,
                            K_CG_EVENT_SUBTYPE_TABLET_POINT,
                        );
                        CGEventSetIntegerValueField(
                            ev,
                            K_CG_TABLET_POINTER_TYPE_FIELD,
                            if event.is_eraser { 3 } else { 1 },
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_PRESSURE_FIELD,
                            event.pressure.clamp(0.0, 1.0) as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_TILT_X_FIELD,
                            event.tilt_x as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_TILT_Y_FIELD,
                            event.tilt_y as f64,
                        );
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_ROTATION_FIELD,
                            event.twist as f64,
                        );
                    }
                    post_and_release(ev);
                    true
                }
                InputActionKind::PointerUp | InputActionKind::StylusUp => {
                    let ev = CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_UP, pt, 0);
                    if !ev.is_null() && matches!(event.kind, InputActionKind::StylusUp) {
                        CGEventSetDoubleValueField(ev, K_CG_TABLET_PRESSURE_FIELD, 0.0);
                        CGEventSetDoubleValueField(
                            ev,
                            K_CG_TABLET_ROTATION_FIELD,
                            event.twist as f64,
                        );
                        if !event.in_proximity {
                            CGEventSetIntegerValueField(
                                ev,
                                K_CG_EVENT_SUBTYPE_FIELD,
                                K_CG_EVENT_SUBTYPE_TABLET_PROXIMITY,
                            );
                            CGEventSetIntegerValueField(ev, K_CG_TABLET_PROXIMITY_ENTERING, 0);
                        }
                    }
                    post_and_release(ev);
                    true
                }
                InputActionKind::Click => {
                    let down =
                        CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_DOWN, pt, 0);
                    let up = CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_UP, pt, 0);
                    post_and_release(down);
                    post_and_release(up);
                    true
                }
                InputActionKind::DoubleClick => {
                    for click_state in [1i64, 2i64] {
                        let down =
                            CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_DOWN, pt, 0);
                        let up =
                            CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_UP, pt, 0);
                        if !down.is_null() {
                            CGEventSetIntegerValueField(down, K_CG_MOUSE_CLICK_STATE, click_state);
                        }
                        if !up.is_null() {
                            CGEventSetIntegerValueField(up, K_CG_MOUSE_CLICK_STATE, click_state);
                        }
                        post_and_release(down);
                        post_and_release(up);
                    }
                    true
                }
                InputActionKind::RightClick => {
                    let down =
                        CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_RIGHT_DOWN, pt, 1);
                    let up = CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_RIGHT_UP, pt, 1);
                    post_and_release(down);
                    post_and_release(up);
                    true
                }
                InputActionKind::Scroll => {
                    let ev = CGEventCreateScrollWheelEvent(
                        std::ptr::null(),
                        K_CG_SCROLL_UNIT_PIXEL,
                        2,
                        event.dy.round() as i32,
                        event.dx.round() as i32,
                    );
                    if !ev.is_null() && event.momentum_phase > 0 {
                        CGEventSetIntegerValueField(
                            ev,
                            K_CG_SCROLL_MOMENTUM_PHASE_FIELD,
                            event.momentum_phase as i64,
                        );
                    }
                    post_and_release(ev);
                    true
                }
                InputActionKind::Gesture => {
                    if let Some(name) = event.gesture_name.as_deref() {
                        match name {
                            "mission_control" => post_shortcut(126, 1 << 18), // Ctrl+Up
                            "app_expose" => post_shortcut(125, 1 << 18),      // Ctrl+Down
                            "space_left" => post_shortcut(123, 1 << 18),      // Ctrl+Left
                            "space_right" => post_shortcut(124, 1 << 18),     // Ctrl+Right
                            "launchpad" => post_shortcut(131, 0),             // Launchpad key
                            "spotlight" => post_shortcut(49, 1 << 20),        // Cmd+Space
                            "app_switcher" => post_shortcut(48, 1 << 20),     // Cmd+Tab
                            "show_desktop" => post_shortcut(103, 0),          // F11
                            "zoom_in" => post_shortcut(24, 1 << 20),          // Cmd+=
                            "zoom_out" => post_shortcut(27, 1 << 20),         // Cmd+-
                            _ => return false,
                        }
                        true
                    } else {
                        false
                    }
                }
                InputActionKind::KeyPress | InputActionKind::KeyDown | InputActionKind::KeyUp => {
                    if let Some(key) = event.key.as_deref() {
                        let flags = modifier_flags(&event.modifiers);
                        if let Some(vk) = key_name_to_vk(key) {
                            match event.kind {
                                InputActionKind::KeyDown => post_key(vk, flags, true),
                                InputActionKind::KeyUp => post_key(vk, flags, false),
                                _ => {
                                    post_key(vk, flags, true);
                                    post_key(vk, flags, false);
                                }
                            }
                            return true;
                        } else if key.chars().count() == 1 {
                            post_unicode(key);
                            return true;
                        }
                    }
                    false
                }
                InputActionKind::Text => {
                    if let Some(text) = event.text.as_deref() {
                        post_unicode(text);
                        true
                    } else {
                        false
                    }
                }
                InputActionKind::Pinch => {
                    let key = if event.dy >= 0.0 { 24 } else { 27 };
                    post_shortcut(key, 1 << 20);
                    true
                }
            }
        }
    }

    unsafe fn post_and_release(ev: *mut c_void) {
        if !ev.is_null() {
            CGEventPost(K_CG_HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
    }

    unsafe fn post_key(vk: u16, flags: u64, down: bool) {
        let ev = CGEventCreateKeyboardEvent(std::ptr::null(), vk, down);
        if !ev.is_null() {
            if flags != 0 {
                CGEventSetFlags(ev, flags);
            }
            post_and_release(ev);
        }
    }

    unsafe fn post_shortcut(vk: u16, flags: u64) {
        post_key(vk, flags, true);
        post_key(vk, flags, false);
    }

    unsafe fn post_unicode(s: &str) {
        let utf16: Vec<u16> = s.encode_utf16().collect();
        if utf16.is_empty() {
            return;
        }
        let down = CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
        let up = CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
        if !down.is_null() {
            CGEventKeyboardSetUnicodeString(down, utf16.len(), utf16.as_ptr());
            post_and_release(down);
        }
        if !up.is_null() {
            CGEventKeyboardSetUnicodeString(up, utf16.len(), utf16.as_ptr());
            post_and_release(up);
        }
    }

    pub fn modifier_flags(mods: &[String]) -> u64 {
        let mut f = 0u64;
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "meta" => f |= 1 << 20,
                "shift" => f |= 1 << 17,
                "alt" | "option" => f |= 1 << 19,
                "ctrl" | "control" => f |= 1 << 18,
                _ => {}
            }
        }
        f
    }

    pub fn key_name_to_vk(key: &str) -> Option<u16> {
        let vk = match key.to_ascii_lowercase().as_str() {
            "a" => 0,
            "s" => 1,
            "d" => 2,
            "f" => 3,
            "h" => 4,
            "g" => 5,
            "z" => 6,
            "x" => 7,
            "c" => 8,
            "v" => 9,
            "b" => 11,
            "q" => 12,
            "w" => 13,
            "e" => 14,
            "r" => 15,
            "y" => 16,
            "t" => 17,
            "1" => 18,
            "2" => 19,
            "3" => 20,
            "4" => 21,
            "6" => 22,
            "5" => 23,
            "=" => 24,
            "9" => 25,
            "7" => 26,
            "-" => 27,
            "8" => 28,
            "0" => 29,
            "]" => 30,
            "o" => 31,
            "u" => 32,
            "[" => 33,
            "i" => 34,
            "p" => 35,
            "return" | "enter" => 36,
            "l" => 37,
            "j" => 38,
            "'" => 39,
            "k" => 40,
            ";" => 41,
            "\\" => 42,
            "," => 43,
            "/" => 44,
            "n" => 45,
            "m" => 46,
            "." => 47,
            "tab" => 48,
            "space" | " " => 49,
            "`" => 50,
            "backspace" | "delete" => 51,
            "forward_delete" | "fwd_delete" => 117,
            "escape" | "esc" => 53,
            "home" => 115,
            "end" => 119,
            "page_up" | "pageup" => 116,
            "page_down" | "pagedown" => 121,
            "left" | "arrowleft" => 123,
            "right" | "arrowright" => 124,
            "down" | "arrowdown" => 125,
            "up" | "arrowup" => 126,
            "f1" => 122,
            "f2" => 120,
            "f3" => 99,
            "f4" => 118,
            "f5" => 96,
            "f6" => 97,
            "f7" => 98,
            "f8" => 100,
            "f9" => 101,
            "f10" => 109,
            "f11" => 103,
            "f12" => 111,
            "brightness_down" => 145,
            "brightness_up" => 144,
            _ => return None,
        };
        Some(vk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stylus_watchdog_auto_releases_after_100ms() {
        let mut wd = StylusWatchdog::new(100);
        let t0 = Instant::now();
        wd.record_down(0.75, t0);
        assert!(wd.pressed);
        assert!(!wd.check_timeout(t0 + Duration::from_millis(60)));
        assert!(wd.check_timeout(t0 + Duration::from_millis(120)));
        assert!(!wd.pressed);
        assert_eq!(wd.last_pressure, 0.0);
        assert_eq!(wd.auto_releases, 1);
    }

    #[test]
    fn trackpad_acceleration_scales_smoothly() {
        let (sx, sy) = accelerate_trackpad_delta(1.0, 0.0, 1.0);
        let (fx, fy) = accelerate_trackpad_delta(20.0, 0.0, 1.0);
        assert!(sx > 0.0 && sy == 0.0);
        assert!(fx / 20.0 > sx / 1.0);
        assert_eq!(fy, 0.0);
    }

    struct MockBackend {
        applied: bool,
    }

    impl InputBackend for MockBackend {
        fn current_cursor_location(&self) -> Option<(f64, f64)> {
            Some((720.0, 450.0))
        }
        fn post_with_bounds(
            &self,
            _event: &InputEvent,
            _cursor: &CursorState,
            _bounds: &DisplayBoundsRect,
        ) -> bool {
            self.applied
        }
    }

    #[test]
    fn strategy_backend_allows_deterministic_injection_testing() {
        let ev = InputEvent {
            kind: InputActionKind::PointerMoveRelative,
            x: 0.0,
            y: 0.0,
            dx: 10.0,
            dy: 0.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            twist: 0.0,
            button: 0,
            is_eraser: false,
            in_proximity: false,
            target_display_id: None,
            momentum_phase: 0,
            gesture_name: None,
            key: None,
            text: None,
            modifiers: Vec::new(),
        };
        let bounds = DisplayBoundsRect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let mut cursor = CursorState::default();
        let mut wd = StylusWatchdog::new(100);
        let res = inject_event_with_backend(
            &ev,
            &mut cursor,
            &mut wd,
            true,
            true,
            &bounds,
            Instant::now(),
            &MockBackend { applied: true },
        );
        assert!(res.applied_os);
        assert!(cursor.x_norm > 0.5);
    }
}
