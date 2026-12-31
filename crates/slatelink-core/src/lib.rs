pub mod audio;
pub mod cache;
pub mod config;
pub mod display;
pub mod input;
pub mod macros;
pub mod metrics;
pub mod network;
pub mod protocol;
pub mod qr;
pub mod security;
pub mod server;
pub mod session;
pub mod transport_quic;
pub mod ws;

use crate::config::{BindMode, DisplayPlacement, ServerConfig};
use crate::network::select_bind_ip;
use crate::session::AppState;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::thread::JoinHandle;

/// Embedded vendor Ed25519 public key for offline `SL1.<payload>.<sig>` license verification.
/// Replace with your production release signing public key before commercial distribution.
pub const DEFAULT_VENDOR_ED25519_PUBKEY: [u8; 32] = [
    0x3b, 0x6a, 0x27, 0xbc, 0xce, 0xb6, 0xa4, 0x2d, 0x62, 0xa3, 0xa8, 0xd0, 0x2a, 0x6f, 0x0d, 0x73,
    0x65, 0x32, 0x15, 0x77, 0x1d, 0xe2, 0x43, 0xa6, 0x3a, 0xc0, 0x48, 0xa1, 0x8b, 0x59, 0xda, 0x29,
];

/// Opaque handle crossing the C ABI boundary into the native SwiftUI/AppKit menu-bar shell.
/// Mirrors the UniFFI split: JSON for low-frequency control state, raw byte pointers for hot-path frames.
pub struct SlateLinkHandle {
    state: AppState,
    rt: Option<tokio::runtime::Runtime>,
    server_thread: Option<JoinHandle<()>>,
}

fn load_config_for_create(
    port: u16,
    usb_only: bool,
    data_dir: Option<std::path::PathBuf>,
) -> ServerConfig {
    let mut cfg = ServerConfig::load_or_default(data_dir);
    if port > 0 {
        cfg.port = port;
    }
    if usb_only {
        cfg.bind_mode = BindMode::UsbOnlyLoopback;
    }
    cfg
}

#[no_mangle]
pub extern "C" fn slatelink_create(port: u16, usb_only: bool) -> *mut SlateLinkHandle {
    let cfg = load_config_for_create(port, usb_only, None);
    let state = AppState::new(cfg, false);
    Box::into_raw(Box::new(SlateLinkHandle {
        state,
        rt: None,
        server_thread: None,
    }))
}

/// Starts the embedded HTTP/WebSocket server thread.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_start(handle: *mut SlateLinkHandle) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    if h.server_thread.is_some() {
        return true;
    }
    let state = h.state.clone();
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return false,
    };
    let join = std::thread::Builder::new()
        .name("slatelink-server".to_string())
        .spawn(move || {
            let _ = rt.block_on(server::run_server(state));
        });
    match join {
        Ok(t) => {
            h.server_thread = Some(t);
            true
        }
        Err(_) => false,
    }
}

/// Signals shutdown and waits for the server thread to exit.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_stop(handle: *mut SlateLinkHandle) {
    let Some(h) = handle.as_mut() else {
        return;
    };
    let _ = h.state.shutdown_tx.send(true);
    if let Some(t) = h.server_thread.take() {
        let _ = t.join();
    }
    h.rt = None;
}

/// Stops the server and releases the `SlateLinkHandle` allocation.
///
/// # Safety
/// `handle` must be null or a unique, valid pointer returned by `slatelink_create`. Must not be used after calling.
#[no_mangle]
pub unsafe extern "C" fn slatelink_free(handle: *mut SlateLinkHandle) {
    if !handle.is_null() {
        slatelink_stop(handle);
        drop(Box::from_raw(handle));
    }
}

/// Returns a newly allocated JSON snapshot string. Caller must free it with `slatelink_string_free`.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_snapshot_json(handle: *const SlateLinkHandle) -> *mut c_char {
    let Some(h) = handle.as_ref() else {
        return std::ptr::null_mut();
    };
    let snap = h.state.snapshot();
    match serde_json::to_string(&snap) {
        Ok(s) => CString::new(s)
            .map(|c| c.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Frees a C string previously allocated by this library.
///
/// # Safety
/// `ptr` must be null or a pointer returned by a `slatelink_*` function that transfers string ownership.
#[no_mangle]
pub unsafe extern "C" fn slatelink_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// Approves a pending pairing request by ID.
///
/// # Safety
/// `handle` must be null or valid; `request_id` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_approve_pairing(
    handle: *mut SlateLinkHandle,
    request_id: *const c_char,
) -> bool {
    let (Some(h), Some(id)) = (handle.as_ref(), cstr_to_str(request_id)) else {
        return false;
    };
    h.state.approve_pairing(id).is_some()
}

/// Rejects a pending pairing request by ID.
///
/// # Safety
/// `handle` must be null or valid; `request_id` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_reject_pairing(
    handle: *mut SlateLinkHandle,
    request_id: *const c_char,
) -> bool {
    let (Some(h), Some(id)) = (handle.as_ref(), cstr_to_str(request_id)) else {
        return false;
    };
    h.state.reject_pairing(id).is_some()
}

/// Revokes a trusted device and closes its active sessions.
///
/// # Safety
/// `handle` must be null or valid; `device_id` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_revoke_device(
    handle: *mut SlateLinkHandle,
    device_id: *const c_char,
) -> bool {
    let (Some(h), Some(id)) = (handle.as_ref(), cstr_to_str(device_id)) else {
        return false;
    };
    h.state.revoke_device(id)
}

/// Rotates the QR pairing nonce immediately and returns the new nonce string. Free with `slatelink_string_free`.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_rotate_pairing_nonce(
    handle: *mut SlateLinkHandle,
) -> *mut c_char {
    let Some(h) = handle.as_ref() else {
        return std::ptr::null_mut();
    };
    let nonce = h.state.rotate_pairing_nonce();
    CString::new(nonce)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Switches between LAN Wi-Fi and USB-only loopback bind modes, triggering a live listener rebind if changed.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_bind_mode(handle: *mut SlateLinkHandle, usb_only: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    let mode = if usb_only {
        BindMode::UsbOnlyLoopback
    } else {
        BindMode::LanWifi
    };
    let changed = {
        let mut inner = h.state.inner.lock();
        let prev_ip = inner.bind_ip;
        let prev_mode = inner.config.bind_mode;
        inner.config.bind_mode = mode;
        let (ip, _) = select_bind_ip(mode, inner.config.selected_interface.as_deref());
        inner.bind_ip = ip;
        inner.diagnostics_cache.invalidate();
        let _ = inner.config.save();
        prev_ip != ip || prev_mode != mode
    };
    if changed {
        h.state.trigger_rebind();
    }
}

/// Re-scans network interfaces and rebinds the listener if the selected RFC 1918 LAN IP changed.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_refresh_network(handle: *mut SlateLinkHandle) -> bool {
    let Some(h) = handle.as_ref() else {
        return false;
    };
    h.state.refresh_network()
}

/// Enables or disables privacy pause mode.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_paused(handle: *mut SlateLinkHandle, paused: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.set_paused(paused);
}

/// Enables or disables the Mac keep-awake power assertion preference.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_keep_awake(handle: *mut SlateLinkHandle, enabled: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.set_keep_awake(enabled);
}

/// Sets the display scaling preset ("larger", "default", or "more_space").
///
/// # Safety
/// `handle` must be null or valid; `preset` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_display_scale(
    handle: *mut SlateLinkHandle,
    preset: *const c_char,
) {
    let (Some(h), Some(p)) = (handle.as_ref(), cstr_to_str(preset)) else {
        return;
    };
    h.state.set_display_scale_preset(p);
}

/// Sets the capture resolution/FPS cap from the host UI.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_capture_quality(
    handle: *mut SlateLinkHandle,
    max_width: u32,
    max_fps: u32,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.set_capture_quality(max_width, max_fps);
}

/// Returns the current negotiated maximum capture width.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_get_capture_max_width(handle: *const SlateLinkHandle) -> u32 {
    let Some(h) = handle.as_ref() else {
        return 1600;
    };
    h.state.inner.lock().capture_max_width
}

/// Returns the current negotiated maximum capture FPS.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_get_capture_max_fps(handle: *const SlateLinkHandle) -> u32 {
    let Some(h) = handle.as_ref() else {
        return 60;
    };
    h.state.inner.lock().capture_max_fps
}

/// Returns whether the 150 ms static-frame 4:4:4 PNG sharpen pass is enabled.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_get_static_sharpen_enabled(
    handle: *const SlateLinkHandle,
) -> bool {
    let Some(h) = handle.as_ref() else {
        return true;
    };
    h.state.inner.lock().config.static_sharpen_enabled
}

/// Updates the frontmost macOS application name for context-aware macro decks.
///
/// # Safety
/// `handle` must be null or valid; `app_name` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_active_app(
    handle: *mut SlateLinkHandle,
    app_name: *const c_char,
) {
    let (Some(h), Some(name)) = (handle.as_ref(), cstr_to_str(app_name)) else {
        return;
    };
    h.state.set_active_app(name);
}

/// Updates virtual display enabled state and placement relative to the primary screen.
///
/// # Safety
/// `handle` must be null or valid; `placement` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_virtual_display(
    handle: *mut SlateLinkHandle,
    enabled: bool,
    placement: *const c_char,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    let parsed = cstr_to_str(placement)
        .map(|s| match s {
            "left" => DisplayPlacement::Left,
            "above" => DisplayPlacement::Above,
            "below" => DisplayPlacement::Below,
            _ => DisplayPlacement::Right,
        })
        .unwrap_or(DisplayPlacement::Right);
    h.state.update_config_and_broadcast(|cfg| {
        cfg.virtual_display_enabled = enabled;
        cfg.display_placement = parsed;
    });
}

/// Enables or disables static-frame 4:4:4 sharpen passes.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_static_sharpen(handle: *mut SlateLinkHandle, enabled: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.update_config_and_broadcast(|cfg| {
        cfg.static_sharpen_enabled = enabled;
    });
}

/// Enables or disables opt-in clipboard sync.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_clipboard_sync(handle: *mut SlateLinkHandle, enabled: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.update_config_and_broadcast(|cfg| {
        cfg.clipboard_sync_enabled = enabled;
    });
}

/// Enables or disables live system audio streaming.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_audio_stream(handle: *mut SlateLinkHandle, enabled: bool) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.update_config_and_broadcast(|cfg| {
        cfg.audio_stream_enabled = enabled;
    });
}

/// Updates the local speaker mute preference.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_mute_local_speakers(
    handle: *mut SlateLinkHandle,
    enabled: bool,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.update_config_and_broadcast(|cfg| {
        cfg.mute_local_speakers = enabled;
    });
}

/// Replaces scraped Accessibility menu-bar shortcuts for the active application.
///
/// # Safety
/// `handle` must be null or valid; string pointers must be null or valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_app_menus(
    handle: *mut SlateLinkHandle,
    app_name: *const c_char,
    menus_json: *const c_char,
) {
    let (Some(h), Some(app), Some(raw)) = (
        handle.as_ref(),
        cstr_to_str(app_name),
        cstr_to_str(menus_json),
    ) else {
        return;
    };
    if let Ok(items) = serde_json::from_str::<Vec<crate::macros::MacroButton>>(raw) {
        h.state.set_ax_menus(app, items);
    }
}

/// Updates the list of shareable macOS windows advertised to connected clients.
///
/// # Safety
/// `handle` must be null or valid; `windows_json` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_windows(
    handle: *mut SlateLinkHandle,
    windows_json: *const c_char,
) {
    let (Some(h), Some(raw)) = (handle.as_ref(), cstr_to_str(windows_json)) else {
        return;
    };
    if let Ok(windows) = serde_json::from_str::<Vec<crate::display::CaptureWindowInfo>>(raw) {
        h.state.set_windows(windows);
    }
}

/// Updates the list of running regular macOS applications advertised to connected clients.
///
/// # Safety
/// `handle` must be null or valid; `apps_json` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_running_apps(
    handle: *mut SlateLinkHandle,
    apps_json: *const c_char,
) {
    let (Some(h), Some(raw)) = (handle.as_ref(), cstr_to_str(apps_json)) else {
        return;
    };
    if let Ok(apps) = serde_json::from_str::<Vec<crate::protocol::RunningAppInfo>>(raw) {
        h.state.set_running_apps(apps);
    }
}

/// Updates capture backend, encoder label, encode timing, and Bonjour state.
///
/// # Safety
/// `handle` must be null or valid; string pointers must be null or valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_capture_metrics(
    handle: *mut SlateLinkHandle,
    capture_backend: *const c_char,
    hardware_encoder: *const c_char,
    capture_to_net_ms: f64,
    bonjour_advertised: bool,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    let mut inner = h.state.inner.lock();
    if let Some(b) = cstr_to_str(capture_backend) {
        inner.capture_source = b.to_string();
    }
    if let Some(e) = cstr_to_str(hardware_encoder) {
        inner.hardware_encoder = e.to_string();
    }
    if capture_to_net_ms.is_finite() && capture_to_net_ms >= 0.0 {
        inner.last_capture_to_net_ms = capture_to_net_ms;
    }
    inner.bonjour_advertised = bonjour_advertised;
}

/// Registers the active CoreGraphics virtual display ID (or `0` to clear).
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_virtual_display_id(
    handle: *mut SlateLinkHandle,
    display_id: u32,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.inner.lock().virtual_display_id = if display_id > 0 {
        Some(display_id)
    } else {
        None
    };
}

/// Returns a newly allocated copy of the current capture target identifier. Free with `slatelink_string_free`.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_capture_target_copy(
    handle: *const SlateLinkHandle,
) -> *mut c_char {
    let Some(h) = handle.as_ref() else {
        return std::ptr::null_mut();
    };
    let target = h.state.inner.lock().capture_target.clone();
    CString::new(target)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Returns `true` when at least one authenticated WebSocket client is connected.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_has_subscribers(handle: *const SlateLinkHandle) -> bool {
    let Some(h) = handle.as_ref() else {
        return false;
    };
    h.state.has_active_subscribers()
}

/// Returns `true` when at least one client is connected and audio streaming is enabled.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn slatelink_should_capture_audio(handle: *const SlateLinkHandle) -> bool {
    let Some(h) = handle.as_ref() else {
        return false;
    };
    h.state.should_capture_audio()
}

/// Pushes a chunk of little-endian signed 16-bit PCM audio to connected clients with audio enabled.
///
/// # Safety
/// `handle` must be null or valid; if `data` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn slatelink_push_audio(
    handle: *mut SlateLinkHandle,
    sample_rate: u32,
    channels: u32,
    data: *const u8,
    len: usize,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    if data.is_null() || len == 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(data, len);
    h.state.push_external_audio(sample_rate, channels, slice);
}

/// Pushes an encoded live JPEG or static 4:4:4 PNG frame to connected clients.
///
/// # Safety
/// `handle` must be null or valid; if `data` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn slatelink_push_frame(
    handle: *mut SlateLinkHandle,
    width: u32,
    height: u32,
    data: *const u8,
    len: usize,
    is_png: bool,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    if data.is_null() || len == 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(data, len);
    h.state.push_external_frame(width, height, slice, is_png);
}

/// Pushes a cropped lossless 4:4:4 PNG sharpen tile (`0x07`) covering the settled dirty rect.
///
/// # Safety
/// `handle` must be null or valid; if `data` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn slatelink_push_sharpen_tile(
    handle: *mut SlateLinkHandle,
    x: u16,
    y: u16,
    tile_w: u16,
    tile_h: u16,
    full_w: u16,
    full_h: u16,
    data: *const u8,
    len: usize,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    if data.is_null() || len == 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(data, len);
    h.state
        .push_external_sharpen_tile(x, y, tile_w, tile_h, full_w, full_h, slice);
}

/// Pushes a hardware VideoToolbox H.264 Annex-B Access Unit (`0x06`).
///
/// # Safety
/// `handle` must be null or valid; if `data` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn slatelink_push_h264(
    handle: *mut SlateLinkHandle,
    width: u32,
    height: u32,
    is_keyframe: bool,
    data: *const u8,
    len: usize,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    if data.is_null() || len == 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(data, len);
    h.state
        .push_external_h264(width, height, is_keyframe, slice);
}

/// Returns `true` if a connected client advertised Secure-Context WebCodecs H.264 support.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create`.
#[no_mangle]
pub unsafe extern "C" fn slatelink_h264_requested(handle: *const SlateLinkHandle) -> bool {
    let Some(h) = handle.as_ref() else {
        return false;
    };
    h.state.h264_requested()
}

/// Pops the newest pending clipboard image data URL pushed by a paired client (free with `slatelink_string_free`).
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create`.
#[no_mangle]
pub unsafe extern "C" fn slatelink_pop_pending_clipboard_image(
    handle: *mut SlateLinkHandle,
) -> *mut c_char {
    let Some(h) = handle.as_ref() else {
        return std::ptr::null_mut();
    };
    match h.state.pop_pending_clipboard_image() {
        Some(url) => CString::new(url)
            .map(|c| c.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

/// Updates the first-run opt-in update check preference.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create`.
#[no_mangle]
pub unsafe extern "C" fn slatelink_set_update_check_opt_in(
    handle: *mut SlateLinkHandle,
    enabled: bool,
) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.set_update_check_opt_in(enabled);
}

/// Verifies and stores an offline Ed25519 license key (`SL1.<payload>.<sig>`).
///
/// # Safety
/// `handle` must be null or valid; `license_key` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn slatelink_activate_license(
    handle: *mut SlateLinkHandle,
    license_key: *const c_char,
) -> bool {
    let (Some(h), Some(key)) = (handle.as_ref(), cstr_to_str(license_key)) else {
        return false;
    };
    h.state
        .activate_license(key, &DEFAULT_VENDOR_ED25519_PUBKEY)
        .is_ok()
}

/// Clears any stored license key and reverts to the trial state.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `slatelink_create`.
#[no_mangle]
pub unsafe extern "C" fn slatelink_clear_license(handle: *mut SlateLinkHandle) {
    let Some(h) = handle.as_ref() else {
        return;
    };
    h.state.clear_license();
}

unsafe fn cstr_to_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    CStr::from_ptr(ptr).to_str().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "slatelink-test-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn slatelink_create_preserves_persisted_bind_mode_when_usb_only_false() {
        let dir = unique_temp_dir("bind-mode");
        let persisted = ServerConfig {
            data_dir: dir.clone(),
            bind_mode: BindMode::UsbOnlyLoopback,
            port: 8420,
            ..Default::default()
        };
        persisted.save().expect("save temp config");

        let cfg = load_config_for_create(9001, false, Some(dir.clone()));
        assert_eq!(cfg.bind_mode, BindMode::UsbOnlyLoopback);
        assert_eq!(cfg.port, 9001);

        let forced = load_config_for_create(0, true, Some(dir.clone()));
        assert_eq!(forced.bind_mode, BindMode::UsbOnlyLoopback);
        assert_eq!(forced.port, 8420);

        let _ = std::fs::remove_dir_all(&dir);

        let empty_dir = unique_temp_dir("bind-mode-default");
        let default_cfg = load_config_for_create(8420, false, Some(empty_dir));
        assert_eq!(default_cfg.bind_mode, BindMode::LanWifi);
    }
}
