use crate::audio::AudioCapability;
use crate::cache::TtlCache;
use crate::config::{BindMode, ClientSurface, DisplayPlacement, ServerConfig};
use crate::display::{
    probe_virtual_display_classes, render_synthetic_workspace_png, CaptureWindowInfo,
    DisplaySummary, FrameAction, StaticFrameDetector, VirtualDisplayProbe,
};
use crate::input::{
    check_accessibility_trusted, inject_macos_event_cached, CursorState, InputEvent,
    InputInjectionResult, InputRuntimeCache, StylusWatchdog,
};
use crate::macros::{deck_for_app, deck_from_ax_items, MacroButton, MacroDeck};
use crate::metrics::{current_rss_mb, HostRuntimeMetrics};
use crate::network::{build_diagnostics, select_bind_ip, NetworkDiagnostics};
use crate::protocol::{
    encode_binary_frame, encode_h264_frame, encode_sharpen_tile_frame, ClientViewport,
    RunningAppInfo, ServerMessage, FRAME_TYPE_AUDIO_PCM_I16, FRAME_TYPE_LIVE_JPEG,
    FRAME_TYPE_LIVE_PNG, FRAME_TYPE_STATIC_PNG_444,
};
use crate::security::{
    compute_trial_days_remaining, constant_time_eq, hash_token, persist_trusted_json,
    sanitize_display_label, verify_offline_license_key, SecurityManager, TrustedDevice,
};
use crate::transport_quic::QuicTransportStatus;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, watch};

/// Pre-serialized broadcast message (Flyweight) so N connected WebSocket writers
/// share one immutable JSON allocation per event instead of re-serializing N times.
#[derive(Debug, Clone)]
pub struct SerializedEvent {
    pub json: Arc<str>,
    pub is_revoked: bool,
}

/// Lock-free hot-path frame counters so telemetry polling never contends with 60 fps frame pushes.
#[derive(Default)]
pub struct FrameCounters {
    pub frames_sent: AtomicU64,
    pub sharp_frames_sent: AtomicU64,
    pub static_suppressed_frames: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingStatus {
    Pending,
    Approved,
    Rejected,
}

pub const PENDING_PAIRING_TTL_SECS: i64 = 300;
pub const PAIRING_NONCE_TTL_SECS: u64 = 600;
pub const MAX_PENDING_PAIRINGS: usize = 32;
pub const PAIR_RATE_LIMIT_MAX_REQUESTS: usize = 6;
pub const PAIR_RATE_LIMIT_WINDOW_SECS: u64 = 60;

/// Separate lock for the 120-240 Hz input hot path so `CGEventPost` never blocks
/// frame pushes, telemetry, or snapshots on `AppStateInner`.
pub struct InputState {
    pub cursor: CursorState,
    pub watchdog: StylusWatchdog,
    pub cache: InputRuntimeCache,
    pub last_input_warning_ts: HashMap<String, Instant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPairing {
    pub request_id: String,
    pub device_name: String,
    pub user_agent: String,
    pub client_ip: String,
    pub sas_code: String,
    pub status: PairingStatus,
    pub created_at: DateTime<Utc>,
    #[serde(skip_serializing)]
    pub client_nonce_hash: String,
    #[serde(skip_serializing)]
    pub issued_token: Option<String>,
    #[serde(skip_serializing)]
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveSession {
    pub session_id: String,
    pub device_id: String,
    pub device_name: String,
    pub client_ip: String,
    pub surface: ClientSurface,
    pub connected_at: DateTime<Utc>,
    pub last_rtt_ms: f64,
    pub input_events_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadedFileRecord {
    pub id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub saved_path: String,
    pub uploaded_by: String,
    pub uploaded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostSnapshot {
    pub host_name: String,
    pub server_url: String,
    pub local_url: String,
    pub qr_payload: String,
    pub host_fingerprint: String,
    pub bind_ip: String,
    pub port: u16,
    pub bind_mode: BindMode,
    pub active_app: String,
    pub capture_source: String,
    pub accessibility_trusted: bool,
    pub virtual_display_probe: VirtualDisplayProbe,
    pub audio_capability: AudioCapability,
    pub quic_status: QuicTransportStatus,
    pub diagnostics: NetworkDiagnostics,
    pub pending_pairings: Vec<PendingPairing>,
    pub active_sessions: Vec<ActiveSession>,
    pub trusted_devices: Vec<TrustedDevice>,
    pub recent_files: Vec<UploadedFileRecord>,
    pub frames_sent: u64,
    pub sharp_frames_sent: u64,
    pub static_suppressed_frames: u64,
    pub watchdog_auto_releases: u64,
    pub paused: bool,
    pub capture_max_width: u32,
    pub capture_max_fps: u32,
    pub transport_security: String,
    pub virtual_display_enabled: bool,
    pub display_placement: DisplayPlacement,
    pub display_scale_preset: String,
    pub keep_awake_enabled: bool,
    pub pairing_expires_in_secs: u64,
    pub static_sharpen_enabled: bool,
    pub clipboard_sync_enabled: bool,
    pub audio_stream_enabled: bool,
    pub mute_local_speakers: bool,
    pub teleprompter_flip_h: bool,
    pub teleprompter_flip_v: bool,
    pub capture_target: String,
    pub windows: Vec<CaptureWindowInfo>,
    pub running_apps: Vec<RunningAppInfo>,
    pub virtual_display_id: Option<u32>,
    pub client_viewport: Option<ClientViewport>,
    pub h264_requested: bool,
    pub trial_days_remaining: u32,
    pub license_tier: String,
    pub license_updates_until_unix: Option<i64>,
    pub update_check_opt_in: bool,
    pub metrics: HostRuntimeMetrics,
    pub displays: Vec<DisplaySummary>,
}

pub struct AppStateInner {
    pub config: ServerConfig,
    pub security: SecurityManager,
    pub bind_ip: IpAddr,
    pub pending_pairings: HashMap<String, PendingPairing>,
    pub pair_rate_limiter: HashMap<String, VecDeque<Instant>>,
    pub active_sessions: HashMap<String, ActiveSession>,
    pub frame_detector: StaticFrameDetector,
    pub paused: bool,
    pub capture_max_width: u32,
    pub capture_max_fps: u32,
    pub active_app: String,
    pub ax_menu_buttons: Vec<MacroButton>,
    pub capture_target: String,
    pub windows: Vec<CaptureWindowInfo>,
    pub running_apps: Vec<RunningAppInfo>,
    pub pairing_nonce_rotated_at: Instant,
    pub virtual_display_id: Option<u32>,
    pub capture_source: String,
    pub hardware_encoder: String,
    pub last_capture_to_net_ms: f64,
    pub bonjour_advertised: bool,
    pub last_live_frame_ts: Option<Instant>,
    pub frame_tick: u64,
    pub recent_frame_instants: VecDeque<Instant>,
    pub diagnostics_cache: TtlCache<NetworkDiagnostics>,
    pub clipboard_text: String,
    pub clipboard_image_data_url: Option<String>,
    pub pending_clipboard_image: Option<String>,
    pub client_viewport: Option<ClientViewport>,
    pub h264_requested: bool,
    pub recent_files: Vec<UploadedFileRecord>,
    pub virtual_display_probe: VirtualDisplayProbe,
    pub audio_capability: AudioCapability,
    pub quic_status: QuicTransportStatus,
    pub auto_approve_loopback: bool,
}

impl AppStateInner {
    pub fn current_macro_deck(&self) -> MacroDeck {
        if !self.ax_menu_buttons.is_empty() {
            deck_from_ax_items(&self.active_app, self.ax_menu_buttons.clone())
        } else {
            deck_for_app(&self.active_app)
        }
    }

    pub fn cached_diagnostics(&mut self, now: Instant) -> NetworkDiagnostics {
        let bind_mode = self.config.bind_mode;
        let selected = self.config.selected_interface.clone();
        let bind_ip = self.bind_ip;
        self.diagnostics_cache
            .get_or_refresh(now, || {
                let (_, interfaces) = select_bind_ip(bind_mode, selected.as_deref());
                build_diagnostics(bind_mode, bind_ip, interfaces)
            })
            .clone()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub inner: Arc<Mutex<AppStateInner>>,
    pub input_state: Arc<Mutex<InputState>>,
    pub frame_counters: Arc<FrameCounters>,
    pub frame_tx: watch::Sender<Option<Arc<Vec<u8>>>>,
    pub audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
    pub control_tx: broadcast::Sender<SerializedEvent>,
    pub shutdown_tx: watch::Sender<bool>,
    pub rebind_tx: watch::Sender<u64>,
    pub active_ws_count: Arc<AtomicUsize>,
}

impl AppState {
    pub fn new(config: ServerConfig, auto_approve_loopback: bool) -> Self {
        let security = SecurityManager::load_or_create(&config.data_dir);
        let (bind_ip, _) = select_bind_ip(config.bind_mode, config.selected_interface.as_deref());
        let sharpen_ms = config.static_sharpen_delay_ms as u64;
        let watchdog_ms = config.slos.stylus_watchdog_ms as u64;
        let virtual_display_probe = probe_virtual_display_classes();
        let audio_capability = AudioCapability::probe();
        let _ = std::fs::create_dir_all(&config.download_dir);

        let inner = AppStateInner {
            config,
            security,
            bind_ip,
            pending_pairings: HashMap::new(),
            pair_rate_limiter: HashMap::new(),
            active_sessions: HashMap::new(),
            frame_detector: StaticFrameDetector::new(sharpen_ms),
            paused: false,
            capture_max_width: 1600,
            capture_max_fps: 60,
            active_app: "macOS System".to_string(),
            ax_menu_buttons: Vec::new(),
            capture_target: "main".to_string(),
            windows: Vec::new(),
            running_apps: Vec::new(),
            pairing_nonce_rotated_at: Instant::now(),
            virtual_display_id: None,
            capture_source: "synthetic_workspace".to_string(),
            hardware_encoder: "jpeg_hybrid".to_string(),
            last_capture_to_net_ms: 0.0,
            bonjour_advertised: false,
            last_live_frame_ts: None,
            frame_tick: 0,
            recent_frame_instants: VecDeque::with_capacity(120),
            diagnostics_cache: TtlCache::new(Duration::from_secs(10)),
            clipboard_text: String::new(),
            clipboard_image_data_url: None,
            pending_clipboard_image: None,
            client_viewport: None,
            h264_requested: false,
            recent_files: Vec::new(),
            virtual_display_probe,
            audio_capability,
            quic_status: QuicTransportStatus::default(),
            auto_approve_loopback,
        };

        let input_state = InputState {
            cursor: CursorState::default(),
            watchdog: StylusWatchdog::new(watchdog_ms),
            cache: InputRuntimeCache::default(),
            last_input_warning_ts: HashMap::new(),
        };

        let (frame_tx, _) = watch::channel(None);
        let (audio_tx, _) = broadcast::channel(32);
        let (control_tx, _) = broadcast::channel(64);
        let (shutdown_tx, _) = watch::channel(false);
        let (rebind_tx, _) = watch::channel(0u64);

        Self {
            inner: Arc::new(Mutex::new(inner)),
            input_state: Arc::new(Mutex::new(input_state)),
            frame_counters: Arc::new(FrameCounters::default()),
            frame_tx,
            audio_tx,
            control_tx,
            shutdown_tx,
            rebind_tx,
            active_ws_count: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Serializes a control message once and fans it out as an immutable `Arc<str>`.
    /// Short-circuits with zero allocation when no WebSocket clients are subscribed.
    pub fn broadcast_control(&self, msg: &ServerMessage) {
        if self.control_tx.receiver_count() == 0 {
            return;
        }
        if let Ok(raw) = serde_json::to_string(msg) {
            let _ = self.control_tx.send(SerializedEvent {
                json: Arc::from(raw),
                is_revoked: matches!(msg, ServerMessage::Revoked { .. }),
            });
        }
    }

    /// Verifies a device token while releasing `AppState.inner` before any disk `fsync`.
    pub fn verify_device_token(&self, token: &str, ip: &str) -> Option<TrustedDevice> {
        let (dev, persist_target) = {
            let mut inner = self.inner.lock();
            let (dev, dirty_json) = inner.security.verify_device_token_deferred(token, ip)?;
            let persist =
                dirty_json.map(|json| (inner.security.trusted_path().to_path_buf(), json));
            (dev, persist)
        };
        if let Some((path, json)) = persist_target {
            persist_trusted_json(&path, &json);
        }
        Some(dev)
    }

    /// Centralized config mutation helper: locks once, updates config, persists atomically,
    /// invalidates derived caches if needed, and broadcasts the updated host state.
    pub fn update_config_and_broadcast<F>(&self, mutate: F)
    where
        F: FnOnce(&mut ServerConfig),
    {
        let (msg, save_res) = {
            let mut inner = self.inner.lock();
            mutate(&mut inner.config);
            inner.diagnostics_cache.invalidate();
            let res = inner.config.save();
            (Self::build_state_updated_message(&inner), res)
        };
        let _ = save_res;
        self.broadcast_control(&msg);
    }

    /// Single entry point for injecting input events under the dedicated hot-path `input_state` lock.
    pub fn inject_input(
        &self,
        session_id: &str,
        event: &InputEvent,
        allow_os_injection: bool,
        throttle_warnings: bool,
    ) -> (InputInjectionResult, Option<String>) {
        let mut ist = self.input_state.lock();
        let InputState {
            cursor,
            watchdog,
            cache,
            last_input_warning_ts,
        } = &mut *ist;
        let res = inject_macos_event_cached(event, cursor, watchdog, cache, allow_os_injection);
        let mut warn_msg = None;
        if !res.applied_os {
            if let Some(note) = res.note.clone() {
                if throttle_warnings {
                    let now = Instant::now();
                    let should_warn = last_input_warning_ts
                        .get(session_id)
                        .is_none_or(|last| now.duration_since(*last) >= Duration::from_secs(4));
                    if should_warn {
                        last_input_warning_ts.insert(session_id.to_string(), now);
                        warn_msg = Some(note);
                    }
                } else {
                    warn_msg = Some(note);
                }
            }
        }
        (res, warn_msg)
    }

    pub fn transport_security_label(bind_mode: BindMode, bind_ip: IpAddr) -> &'static str {
        if bind_mode == BindMode::UsbOnlyLoopback || bind_ip.is_loopback() {
            "loopback_usb"
        } else {
            "unencrypted_http_lan"
        }
    }

    pub fn trigger_rebind(&self) {
        let next = self.rebind_tx.borrow().wrapping_add(1);
        let _ = self.rebind_tx.send(next);
    }

    /// Re-evaluates active RFC 1918 LAN interfaces (e.g., on Wi-Fi change or wake from sleep).
    /// Returns `true` and triggers a listener rebind if the selected bind IP changed.
    pub fn refresh_network(&self) -> bool {
        let changed = {
            let mut inner = self.inner.lock();
            let prev_ip = inner.bind_ip;
            let (next_ip, interfaces) = select_bind_ip(
                inner.config.bind_mode,
                inner.config.selected_interface.as_deref(),
            );
            inner.bind_ip = next_ip;
            let diag = build_diagnostics(inner.config.bind_mode, next_ip, interfaces);
            inner.diagnostics_cache.set(diag, Instant::now());
            if prev_ip != next_ip {
                inner.security.rotate_pairing_nonce();
                inner.pairing_nonce_rotated_at = Instant::now();
                true
            } else {
                false
            }
        };
        if changed {
            self.trigger_rebind();
            self.broadcast_state();
        }
        changed
    }

    /// Per-IP sliding-window rate limit for unauthenticated pairing requests.
    /// Returns `true` if the request is permitted, `false` if throttled.
    pub fn check_pair_rate_limit(&self, client_ip: &str, now: Instant) -> bool {
        let window = Duration::from_secs(PAIR_RATE_LIMIT_WINDOW_SECS);
        let mut inner = self.inner.lock();
        // Bound map growth even under spoofed source churn.
        inner.pair_rate_limiter.retain(|_, q| {
            while let Some(&front) = q.front() {
                if now.duration_since(front) >= window {
                    q.pop_front();
                } else {
                    break;
                }
            }
            !q.is_empty()
        });
        let entry = inner
            .pair_rate_limiter
            .entry(client_ip.to_string())
            .or_default();
        if entry.len() >= PAIR_RATE_LIMIT_MAX_REQUESTS {
            return false;
        }
        entry.push_back(now);
        true
    }

    pub fn set_paused(&self, paused: bool) {
        {
            let mut inner = self.inner.lock();
            inner.paused = paused;
            if !paused {
                inner.last_live_frame_ts = None;
            }
        }
        if paused {
            self.frame_tx
                .send_replace(Some(cached_paused_frame_packet()));
        } else {
            self.maybe_emit_synthetic_frame(true);
        }
        self.broadcast_state();
    }

    pub fn rotate_pairing_nonce(&self) -> String {
        let mut inner = self.inner.lock();
        let nonce = inner.security.rotate_pairing_nonce();
        inner.pairing_nonce_rotated_at = Instant::now();
        nonce
    }

    pub fn set_capture_quality(&self, max_width: u32, max_fps: u32) {
        {
            let mut inner = self.inner.lock();
            inner.capture_max_width = max_width.clamp(640, 2560);
            inner.capture_max_fps = max_fps.clamp(15, 60);
        }
        self.broadcast_state();
    }

    pub fn set_display_scale_preset(&self, preset: &str) {
        let normalized = match preset {
            "larger" => "larger",
            "more_space" => "more_space",
            "match_client" => "match_client",
            "4k" => "4k",
            _ => "default",
        };
        self.update_config_and_broadcast(|cfg| {
            cfg.display_scale_preset = normalized.to_string();
        });
    }

    pub fn set_client_viewport(&self, mut vp: ClientViewport) {
        vp.width = vp.width.clamp(320, 4096);
        vp.height = vp.height.clamp(240, 4096);
        vp.dpr = vp.dpr.clamp(1.0, 4.0);
        vp.orientation = if vp.height > vp.width {
            "portrait".to_string()
        } else {
            "landscape".to_string()
        };
        self.inner.lock().client_viewport = Some(vp);
    }

    pub fn set_h264_requested(&self, requested: bool) {
        self.inner.lock().h264_requested = requested;
    }

    pub fn h264_requested(&self) -> bool {
        self.inner.lock().h264_requested
    }

    pub fn set_pending_clipboard_image(&self, data_url: String) {
        let mut inner = self.inner.lock();
        inner.clipboard_image_data_url = Some(data_url.clone());
        inner.pending_clipboard_image = Some(data_url);
    }

    pub fn pop_pending_clipboard_image(&self) -> Option<String> {
        self.inner.lock().pending_clipboard_image.take()
    }

    pub fn set_update_check_opt_in(&self, enabled: bool) {
        self.update_config_and_broadcast(|cfg| {
            cfg.update_check_opt_in = enabled;
        });
    }

    pub fn activate_license(
        &self,
        license_key: &str,
        vendor_pubkey_bytes: &[u8],
    ) -> Result<String, String> {
        let payload = verify_offline_license_key(license_key, vendor_pubkey_bytes)
            .ok_or_else(|| "Invalid or tampered Ed25519 license key.".to_string())?;
        let tier = payload.tier.clone();
        self.update_config_and_broadcast(|cfg| {
            cfg.license.tier = payload.tier;
            cfg.license.offline_verified = true;
            cfg.license.license_key = Some(license_key.trim().to_string());
            cfg.license.updates_until_unix = Some(payload.updates_until_unix);
        });
        Ok(tier)
    }

    pub fn clear_license(&self) {
        self.update_config_and_broadcast(|cfg| {
            cfg.license.tier = "trial_14_day".to_string();
            cfg.license.offline_verified = true;
            cfg.license.license_key = None;
            cfg.license.updates_until_unix = None;
        });
    }

    pub fn local_url(&self) -> String {
        let inner = self.inner.lock();
        format!(
            "http://{}.local:{}",
            inner.config.host_local_slug(),
            inner.config.port
        )
    }

    pub fn set_keep_awake(&self, enabled: bool) {
        self.update_config_and_broadcast(|cfg| {
            cfg.keep_awake_enabled = enabled;
        });
    }

    fn expire_pending_pairings(inner: &mut AppStateInner, now: DateTime<Utc>) {
        inner.pending_pairings.retain(|_, p| {
            let age = (now - p.created_at).num_seconds();
            age <= PENDING_PAIRING_TTL_SECS
        });
    }

    fn prune_pending_pairings(inner: &mut AppStateInner, now: DateTime<Utc>) {
        Self::expire_pending_pairings(inner, now);
        while inner.pending_pairings.len() >= MAX_PENDING_PAIRINGS {
            let oldest = inner
                .pending_pairings
                .iter()
                .min_by_key(|(_, p)| p.created_at)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                inner.pending_pairings.remove(&k);
            } else {
                break;
            }
        }
    }

    pub fn verify_pairing_status(
        &self,
        request_id: &str,
        client_nonce: &str,
    ) -> Option<PendingPairing> {
        let mut inner = self.inner.lock();
        let now = Utc::now();
        Self::prune_pending_pairings(&mut inner, now);
        let p = inner.pending_pairings.get(request_id)?;
        let expected_hash = hash_token(client_nonce);
        if !constant_time_eq(p.client_nonce_hash.as_bytes(), expected_hash.as_bytes()) {
            return None;
        }
        Some(p.clone())
    }

    #[inline]
    pub fn has_active_subscribers(&self) -> bool {
        self.active_ws_count.load(Ordering::Relaxed) > 0
    }

    pub fn base_url(&self) -> String {
        let inner = self.inner.lock();
        let host = inner.bind_ip.to_string();
        format!("http://{}:{}", host, inner.config.port)
    }

    pub fn request_pairing(
        &self,
        device_name: &str,
        user_agent: &str,
        client_nonce: &str,
        client_ip: &str,
    ) -> PendingPairing {
        let mut inner = self.inner.lock();
        let now = Utc::now();
        Self::prune_pending_pairings(&mut inner, now);
        let clean_name = sanitize_display_label(device_name, 64);
        let sas_code = inner.security.compute_sas(client_nonce, &clean_name);
        let req_id = uuid::Uuid::new_v4().to_string();

        let should_auto =
            inner.auto_approve_loopback && (client_ip == "127.0.0.1" || client_ip == "::1");

        let mut req = PendingPairing {
            request_id: req_id.clone(),
            device_name: clean_name.clone(),
            user_agent: sanitize_display_label(user_agent, 128),
            client_ip: client_ip.to_string(),
            sas_code,
            status: PairingStatus::Pending,
            created_at: now,
            client_nonce_hash: hash_token(client_nonce),
            issued_token: None,
            device_id: None,
        };

        if should_auto {
            let dev_id = uuid::Uuid::new_v4().to_string();
            let token =
                inner
                    .security
                    .issue_device_token(&dev_id, &clean_name, &req.user_agent, client_ip);
            req.status = PairingStatus::Approved;
            req.issued_token = Some(token);
            req.device_id = Some(dev_id);
        }

        inner.pending_pairings.insert(req_id, req.clone());
        req
    }

    pub fn approve_pairing(&self, request_id: &str) -> Option<PendingPairing> {
        let mut inner = self.inner.lock();
        Self::expire_pending_pairings(&mut inner, Utc::now());
        let (device_name, user_agent, client_ip) = {
            let p = inner.pending_pairings.get(request_id)?;
            if p.status != PairingStatus::Pending {
                return Some(p.clone());
            }
            (
                p.device_name.clone(),
                p.user_agent.clone(),
                p.client_ip.clone(),
            )
        };
        let dev_id = uuid::Uuid::new_v4().to_string();
        let token =
            inner
                .security
                .issue_device_token(&dev_id, &device_name, &user_agent, &client_ip);
        let p = inner.pending_pairings.get_mut(request_id)?;
        p.status = PairingStatus::Approved;
        p.device_id = Some(dev_id);
        p.issued_token = Some(token);
        Some(p.clone())
    }

    pub fn reject_pairing(&self, request_id: &str) -> Option<PendingPairing> {
        let mut inner = self.inner.lock();
        Self::expire_pending_pairings(&mut inner, Utc::now());
        let p = inner.pending_pairings.get_mut(request_id)?;
        p.status = PairingStatus::Rejected;
        p.issued_token = None;
        Some(p.clone())
    }

    pub fn revoke_device(&self, device_id: &str) -> bool {
        let mut inner = self.inner.lock();
        let removed = inner.security.revoke_device(device_id);
        inner
            .active_sessions
            .retain(|_, s| s.device_id != device_id);
        drop(inner);
        if removed {
            self.broadcast_control(&ServerMessage::Revoked {
                reason: "Device access revoked on Mac.".to_string(),
            });
        }
        removed
    }

    pub fn set_active_app(&self, app_name: &str) {
        let clean = sanitize_display_label(app_name, 64);
        let deck = {
            let mut inner = self.inner.lock();
            if inner.active_app != clean {
                inner.active_app = clean.clone();
                inner.ax_menu_buttons.clear();
                Some(deck_for_app(&clean))
            } else {
                None
            }
        };
        if let Some(deck) = deck {
            self.broadcast_control(&ServerMessage::MacroDeckUpdated {
                macro_deck: Box::new(deck),
            });
        }
    }

    pub fn set_ax_menus(&self, app_name: &str, items: Vec<MacroButton>) {
        let deck = {
            let mut inner = self.inner.lock();
            if !app_name.is_empty() {
                inner.active_app = sanitize_display_label(app_name, 64);
            }
            inner.ax_menu_buttons = items.clone();
            deck_from_ax_items(&inner.active_app, items)
        };
        self.broadcast_control(&ServerMessage::MacroDeckUpdated {
            macro_deck: Box::new(deck),
        });
    }

    pub fn set_windows(&self, windows: Vec<CaptureWindowInfo>) {
        let target = {
            let mut inner = self.inner.lock();
            inner.windows = windows.clone();
            inner.capture_target.clone()
        };
        self.broadcast_control(&ServerMessage::WindowsUpdated {
            capture_target: target,
            windows,
        });
    }

    pub fn set_running_apps(&self, apps: Vec<RunningAppInfo>) {
        let changed = {
            let mut inner = self.inner.lock();
            let prev_sig: Vec<_> = inner
                .running_apps
                .iter()
                .map(|a| (&a.bundle_id, a.pid, a.is_active))
                .collect();
            let next_sig: Vec<_> = apps
                .iter()
                .map(|a| (&a.bundle_id, a.pid, a.is_active))
                .collect();
            if prev_sig != next_sig {
                inner.running_apps = apps.clone();
                true
            } else {
                false
            }
        };
        if changed {
            self.broadcast_control(&ServerMessage::RunningAppsUpdated { apps });
        }
    }

    pub fn set_capture_target(&self, target: &str) {
        let (clean, windows) = {
            let mut inner = self.inner.lock();
            inner.capture_target = target.to_string();
            (inner.capture_target.clone(), inner.windows.clone())
        };
        self.broadcast_control(&ServerMessage::WindowsUpdated {
            capture_target: clean,
            windows,
        });
        self.broadcast_state();
    }

    pub fn current_macro_deck(&self) -> MacroDeck {
        self.inner.lock().current_macro_deck()
    }

    fn record_emitted_frame(inner: &mut AppStateInner, now: Instant) {
        inner.recent_frame_instants.push_back(now);
        let cutoff = now.checked_sub(Duration::from_secs(2));
        while let Some(&front) = inner.recent_frame_instants.front() {
            if cutoff.is_some_and(|c| front < c) {
                inner.recent_frame_instants.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn measured_fps(inner: &AppStateInner, now: Instant) -> u32 {
        let Some(cutoff) = now.checked_sub(Duration::from_secs(2)) else {
            return 0;
        };
        let count = inner
            .recent_frame_instants
            .iter()
            .filter(|&&t| t >= cutoff)
            .count();
        ((count as f64) / 2.0).round() as u32
    }

    /// Called by Swift `MediaEngine` (ScreenCaptureKit / VideoToolbox) to push live encoded frames
    /// without going through JSON serialization. Uses latest-frame-only `watch` channel for
    /// zero-copy fan-out with no head-of-line queue lag.
    pub fn push_external_frame(&self, width: u32, height: u32, bytes: &[u8], is_png: bool) {
        let now = Instant::now();
        let ts_us = unix_ts_us();
        let frame_type = if is_png {
            FRAME_TYPE_STATIC_PNG_444
        } else {
            FRAME_TYPE_LIVE_JPEG
        };

        let packet = {
            let mut inner = self.inner.lock();
            if inner.paused {
                return;
            }
            inner.capture_source = "screencapturekit".to_string();
            inner.last_live_frame_ts = Some(now);
            let sharpen_enabled = inner.config.static_sharpen_enabled;
            let action =
                inner
                    .frame_detector
                    .observe_with_format(bytes, now, sharpen_enabled, is_png);
            match action {
                FrameAction::EmitLive => {
                    if is_png {
                        self.frame_counters
                            .sharp_frames_sent
                            .fetch_add(1, Ordering::Relaxed);
                    } else {
                        self.frame_counters
                            .frames_sent
                            .fetch_add(1, Ordering::Relaxed);
                    }
                    Self::record_emitted_frame(&mut inner, now);
                    Some(encode_binary_frame(frame_type, width, height, ts_us, bytes))
                }
                FrameAction::EmitStaticSharpen => {
                    // Never mislabel JPEG bytes as 0x02 (PNG), which breaks strict browser decoders.
                    let emit_type = if is_png {
                        self.frame_counters
                            .sharp_frames_sent
                            .fetch_add(1, Ordering::Relaxed);
                        FRAME_TYPE_STATIC_PNG_444
                    } else {
                        self.frame_counters
                            .static_suppressed_frames
                            .fetch_add(1, Ordering::Relaxed);
                        return;
                    };
                    Self::record_emitted_frame(&mut inner, now);
                    Some(encode_binary_frame(emit_type, width, height, ts_us, bytes))
                }
                FrameAction::SuppressIdle => {
                    self.frame_counters
                        .static_suppressed_frames
                        .fetch_add(1, Ordering::Relaxed);
                    None
                }
            }
        };

        if let Some(pkt) = packet {
            self.frame_tx.send_replace(Some(Arc::new(pkt)));
        }
    }

    /// Pushes a cropped lossless 4:4:4 PNG sharpen tile (`0x07`) covering the settled dirty region.
    #[allow(clippy::too_many_arguments)]
    pub fn push_external_sharpen_tile(
        &self,
        x: u16,
        y: u16,
        tile_w: u16,
        tile_h: u16,
        full_w: u16,
        full_h: u16,
        png_bytes: &[u8],
    ) {
        if png_bytes.is_empty() || tile_w == 0 || tile_h == 0 || !self.has_active_subscribers() {
            return;
        }
        let now = Instant::now();
        {
            let mut inner = self.inner.lock();
            if inner.paused || !inner.config.static_sharpen_enabled {
                return;
            }
            inner.last_live_frame_ts = Some(now);
            Self::record_emitted_frame(&mut inner, now);
        }
        self.frame_counters
            .sharp_frames_sent
            .fetch_add(1, Ordering::Relaxed);
        let pkt = encode_sharpen_tile_frame(
            x,
            y,
            tile_w,
            tile_h,
            full_w,
            full_h,
            unix_ts_us(),
            png_bytes,
        );
        self.frame_tx.send_replace(Some(Arc::new(pkt)));
    }

    /// Pushes a hardware VideoToolbox H.264 Annex-B Access Unit (`0x06`) for WebCodecs-capable clients.
    pub fn push_external_h264(&self, width: u32, height: u32, is_keyframe: bool, annex_b: &[u8]) {
        if annex_b.is_empty() || !self.has_active_subscribers() {
            return;
        }
        let now = Instant::now();
        {
            let mut inner = self.inner.lock();
            if inner.paused {
                return;
            }
            inner.capture_source = "screencapturekit".to_string();
            inner.last_live_frame_ts = Some(now);
            Self::record_emitted_frame(&mut inner, now);
        }
        self.frame_counters
            .frames_sent
            .fetch_add(1, Ordering::Relaxed);
        let pkt = encode_h264_frame(width, height, unix_ts_us(), is_keyframe, annex_b);
        self.frame_tx.send_replace(Some(Arc::new(pkt)));
    }

    #[inline]
    pub fn should_capture_audio(&self) -> bool {
        if !self.has_active_subscribers() {
            return false;
        }
        let inner = self.inner.lock();
        !inner.paused && inner.config.audio_stream_enabled
    }

    pub fn push_external_audio(&self, sample_rate: u32, channels: u32, pcm_i16_le: &[u8]) {
        if pcm_i16_le.is_empty() || self.audio_tx.receiver_count() == 0 {
            return;
        }
        {
            let inner = self.inner.lock();
            if inner.paused || !inner.config.audio_stream_enabled {
                return;
            }
        }
        let pkt = Arc::new(encode_binary_frame(
            FRAME_TYPE_AUDIO_PCM_I16,
            sample_rate,
            channels,
            unix_ts_us(),
            pcm_i16_le,
        ));
        let _ = self.audio_tx.send(pkt);
    }

    /// Emits a synthetic workspace PNG frame if no external ScreenCaptureKit frame arrived recently.
    /// Renders the PNG outside `state.inner.lock()` so input and telemetry never stall.
    pub fn maybe_emit_synthetic_frame(&self, force: bool) {
        let now = Instant::now();
        let (cx, cy) = {
            let ist = self.input_state.lock();
            (ist.cursor.x_norm, ist.cursor.y_norm)
        };
        let params = {
            let mut inner = self.inner.lock();
            if inner.paused {
                return;
            }
            if !self.has_active_subscribers() && !force {
                return;
            }
            if let Some(last) = inner.last_live_frame_ts {
                if now.duration_since(last).as_millis() < 1200 {
                    return;
                }
            }
            inner.capture_source = "synthetic_workspace".to_string();
            inner.frame_tick = inner.frame_tick.wrapping_add(1);
            let tick = inner.frame_tick;
            let sharpen_enabled = inner.config.static_sharpen_enabled;
            let is_sharp = sharpen_enabled && tick.is_multiple_of(8);
            (tick, inner.active_app.clone(), is_sharp)
        };

        let (tick, app, is_sharp) = params;
        let png = render_synthetic_workspace_png(800, 480, tick, &app, cx, cy, is_sharp);
        let ftype = if is_sharp {
            FRAME_TYPE_STATIC_PNG_444
        } else {
            FRAME_TYPE_LIVE_PNG
        };
        let pkt = Arc::new(encode_binary_frame(ftype, 800, 480, unix_ts_us(), &png));

        {
            let mut inner = self.inner.lock();
            if inner.paused {
                return;
            }
            if is_sharp {
                self.frame_counters
                    .sharp_frames_sent
                    .fetch_add(1, Ordering::Relaxed);
            } else {
                self.frame_counters
                    .frames_sent
                    .fetch_add(1, Ordering::Relaxed);
            }
            Self::record_emitted_frame(&mut inner, now);
        }
        self.frame_tx.send_replace(Some(pkt));
    }

    pub fn last_frame_packet(&self) -> Option<Arc<Vec<u8>>> {
        self.frame_tx.borrow().clone()
    }

    pub fn snapshot(&self) -> HostSnapshot {
        let watchdog_auto_releases = self.input_state.lock().watchdog.auto_releases;
        let now = Instant::now();
        let mut inner = self.inner.lock();
        Self::expire_pending_pairings(&mut inner, Utc::now());
        let diagnostics = inner.cached_diagnostics(now);
        let elapsed_nonce = now.duration_since(inner.pairing_nonce_rotated_at).as_secs();
        if elapsed_nonce >= PAIRING_NONCE_TTL_SECS {
            inner.security.rotate_pairing_nonce();
            inner.pairing_nonce_rotated_at = now;
        }
        let pairing_expires_in_secs = PAIRING_NONCE_TTL_SECS
            .saturating_sub(now.duration_since(inner.pairing_nonce_rotated_at).as_secs());
        let server_url = format!("http://{}:{}", inner.bind_ip, inner.config.port);
        let local_url = format!(
            "http://{}.local:{}",
            inner.config.host_local_slug(),
            inner.config.port
        );
        let qr_payload = inner.security.pairing_qr_payload(&server_url);

        let mut displays = vec![DisplaySummary {
            id: "main".to_string(),
            label: "Primary Mac Display".to_string(),
            width: 1440,
            height: 900,
            scale: 2,
            is_virtual: false,
            placement: None,
        }];
        if inner.config.virtual_display_enabled && inner.virtual_display_probe.supported {
            displays.push(DisplaySummary {
                id: "virtual-1".to_string(),
                label: "SlateLink Extended Display".to_string(),
                width: 1920,
                height: 1080,
                scale: inner.config.hidpi_scale,
                is_virtual: true,
                placement: Some(inner.config.display_placement),
            });
        }

        let mut pending: Vec<_> = inner
            .pending_pairings
            .values()
            .filter(|p| p.status == PairingStatus::Pending)
            .cloned()
            .collect();
        pending.sort_by(|a, b| b.created_at.cmp(&a.created_at));

        let mut sessions: Vec<_> = inner.active_sessions.values().cloned().collect();
        sessions.sort_by(|a, b| b.connected_at.cmp(&a.connected_at));

        HostSnapshot {
            host_name: inner.config.host_name.clone(),
            server_url,
            local_url,
            qr_payload,
            host_fingerprint: inner.security.host_fingerprint.clone(),
            bind_ip: inner.bind_ip.to_string(),
            port: inner.config.port,
            bind_mode: inner.config.bind_mode,
            active_app: inner.active_app.clone(),
            capture_source: inner.capture_source.clone(),
            accessibility_trusted: check_accessibility_trusted(),
            virtual_display_probe: inner.virtual_display_probe.clone(),
            audio_capability: inner.audio_capability.clone(),
            quic_status: inner.quic_status.clone(),
            diagnostics,
            pending_pairings: pending,
            active_sessions: sessions,
            trusted_devices: inner.security.list_trusted(),
            recent_files: inner.recent_files.clone(),
            frames_sent: self.frame_counters.frames_sent.load(Ordering::Relaxed),
            sharp_frames_sent: self
                .frame_counters
                .sharp_frames_sent
                .load(Ordering::Relaxed),
            static_suppressed_frames: self
                .frame_counters
                .static_suppressed_frames
                .load(Ordering::Relaxed),
            watchdog_auto_releases,
            paused: inner.paused,
            capture_max_width: inner.capture_max_width,
            capture_max_fps: inner.capture_max_fps,
            transport_security: Self::transport_security_label(
                inner.config.bind_mode,
                inner.bind_ip,
            )
            .to_string(),
            virtual_display_enabled: inner.config.virtual_display_enabled,
            display_placement: inner.config.display_placement,
            display_scale_preset: inner.config.display_scale_preset.clone(),
            keep_awake_enabled: inner.config.keep_awake_enabled,
            pairing_expires_in_secs,
            static_sharpen_enabled: inner.config.static_sharpen_enabled,
            clipboard_sync_enabled: inner.config.clipboard_sync_enabled,
            audio_stream_enabled: inner.config.audio_stream_enabled,
            mute_local_speakers: inner.config.mute_local_speakers,
            teleprompter_flip_h: inner.config.teleprompter_flip_h,
            teleprompter_flip_v: inner.config.teleprompter_flip_v,
            capture_target: inner.capture_target.clone(),
            windows: inner.windows.clone(),
            running_apps: inner.running_apps.clone(),
            virtual_display_id: inner.virtual_display_id,
            client_viewport: inner.client_viewport.clone(),
            h264_requested: inner.h264_requested,
            trial_days_remaining: compute_trial_days_remaining(
                inner.security.created_at,
                Utc::now(),
            ),
            license_tier: inner.config.license.tier.clone(),
            license_updates_until_unix: inner.config.license.updates_until_unix,
            update_check_opt_in: inner.config.update_check_opt_in,
            metrics: HostRuntimeMetrics {
                rss_mb: current_rss_mb(),
                idle_rss_slo_mb: inner.config.slos.idle_rss_mb,
                active_rss_slo_mb: inner.config.slos.active_rss_mb,
                capture_backend: inner.capture_source.clone(),
                hardware_encoder: inner.hardware_encoder.clone(),
                last_capture_to_net_ms: inner.last_capture_to_net_ms,
                actual_fps: Self::measured_fps(&inner, Instant::now()),
                audio_streaming_active: inner.config.audio_stream_enabled,
                bonjour_advertised: inner.bonjour_advertised,
            },
            displays,
        }
    }

    fn build_state_updated_message(inner: &AppStateInner) -> ServerMessage {
        ServerMessage::StateUpdated {
            clipboard_enabled: inner.config.clipboard_sync_enabled,
            static_sharpen_enabled: inner.config.static_sharpen_enabled,
            teleprompter_flip_h: inner.config.teleprompter_flip_h,
            teleprompter_flip_v: inner.config.teleprompter_flip_v,
            virtual_display_enabled: inner.config.virtual_display_enabled,
            display_placement: inner.config.display_placement,
            display_scale_preset: inner.config.display_scale_preset.clone(),
            keep_awake_enabled: inner.config.keep_awake_enabled,
            capture_max_width: inner.capture_max_width,
            capture_max_fps: inner.capture_max_fps,
            audio_stream_enabled: inner.config.audio_stream_enabled,
            mute_local_speakers: inner.config.mute_local_speakers,
            paused: inner.paused,
            capture_target: inner.capture_target.clone(),
        }
    }

    pub fn broadcast_state(&self) {
        let msg = {
            let inner = self.inner.lock();
            Self::build_state_updated_message(&inner)
        };
        self.broadcast_control(&msg);
    }
}

fn cached_paused_frame_packet() -> Arc<Vec<u8>> {
    static PAUSED_PACKET: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
    Arc::clone(PAUSED_PACKET.get_or_init(|| {
        let png = render_paused_png(320, 180);
        Arc::new(encode_binary_frame(
            FRAME_TYPE_STATIC_PNG_444,
            320,
            180,
            0,
            &png,
        ))
    }))
}

/// Renders a minimal dark slate PNG frame shown cleanly when Privacy Pause is active.
fn render_paused_png(width: u32, height: u32) -> Vec<u8> {
    let w = width.clamp(64, 640) as usize;
    let h = height.clamp(64, 360) as usize;
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.chunks_exact_mut(4) {
        px[0] = 15;
        px[1] = 18;
        px[2] = 22;
        px[3] = 255;
    }
    let mut out = Vec::with_capacity(2048);
    {
        let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut out), w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&rgba);
        }
    }
    out
}

pub fn unix_ts_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

pub fn unix_ts_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_jpeg_never_emits_as_png_sharpen_header() {
        let tmp = std::env::temp_dir().join(format!("slatelink-sess-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            static_sharpen_delay_ms: 0,
            ..Default::default()
        };
        let state = AppState::new(cfg, true);

        let fake_jpeg = [0xFFu8, 0xD8, 0xFF, 0xE0, 0x01, 0x02];
        state.push_external_frame(640, 360, &fake_jpeg, false);
        let pkt1 = state.frame_tx.borrow().clone().expect("live jpeg emitted");
        assert_eq!(pkt1[0], FRAME_TYPE_LIVE_JPEG);

        // Repeat identical JPEG after 0 ms sharpen delay -> must NOT emit 0x02 PNG header!
        state.push_external_frame(640, 360, &fake_jpeg, false);
        let pkt2 = state.frame_tx.borrow().clone().unwrap();
        assert_eq!(pkt2[0], FRAME_TYPE_LIVE_JPEG);
        assert_eq!(
            state
                .frame_counters
                .sharp_frames_sent
                .load(Ordering::Relaxed),
            0
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn watch_channel_keeps_only_latest_frame() {
        let tmp = std::env::temp_dir().join(format!("slatelink-watch-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            ..Default::default()
        };
        let state = AppState::new(cfg, true);
        let mut rx = state.frame_tx.subscribe();

        state.push_external_frame(320, 200, b"frame-1", false);
        state.push_external_frame(320, 200, b"frame-2", false);
        state.push_external_frame(320, 200, b"frame-3", false);

        assert!(rx.has_changed().unwrap());
        let latest = rx.borrow_and_update().clone().unwrap();
        assert!(latest.ends_with(b"frame-3"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn paused_state_suppresses_synthetic_and_external_frames() {
        let tmp = std::env::temp_dir().join(format!("slatelink-pause-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            ..Default::default()
        };
        let state = AppState::new(cfg, true);

        state.set_paused(true);
        let paused_pkt = state
            .frame_tx
            .borrow()
            .clone()
            .expect("paused frame emitted");
        assert_eq!(paused_pkt[0], FRAME_TYPE_STATIC_PNG_444);

        // Neither synthetic ticker nor external frame may overwrite the paused frame.
        state.maybe_emit_synthetic_frame(true);
        state.push_external_frame(640, 360, b"live-secret", false);
        let after = state.frame_tx.borrow().clone().unwrap();
        assert!(Arc::ptr_eq(&paused_pkt, &after));
        assert_eq!(state.frame_counters.frames_sent.load(Ordering::Relaxed), 0);

        state.set_paused(false);
        let resumed = state.frame_tx.borrow().clone().unwrap();
        assert!(!Arc::ptr_eq(&paused_pkt, &resumed));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pairing_status_requires_matching_nonce_and_caps_pending() {
        let tmp = std::env::temp_dir().join(format!("slatelink-pair-sec-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            ..Default::default()
        };
        let state = AppState::new(cfg, false);

        let p = state.request_pairing("iPad", "Safari", "secret-nonce-1", "192.168.1.50");
        assert!(state
            .verify_pairing_status(&p.request_id, "wrong-nonce")
            .is_none());
        assert!(state
            .verify_pairing_status(&p.request_id, "secret-nonce-1")
            .is_some());

        for i in 0..40 {
            state.request_pairing(&format!("Dev {i}"), "UA", &format!("n{i}"), "192.168.1.50");
        }
        assert!(state.inner.lock().pending_pairings.len() <= MAX_PENDING_PAIRINGS);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pair_rate_limit_throttles_after_window_cap() {
        let tmp = std::env::temp_dir().join(format!("slatelink-pair-rl-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            ..Default::default()
        };
        let state = AppState::new(cfg, false);
        let t0 = Instant::now();
        for _ in 0..PAIR_RATE_LIMIT_MAX_REQUESTS {
            assert!(state.check_pair_rate_limit("192.168.1.99", t0));
        }
        assert!(!state.check_pair_rate_limit("192.168.1.99", t0 + Duration::from_secs(5)));
        assert!(state.check_pair_rate_limit("192.168.1.100", t0 + Duration::from_secs(5)));
        assert!(state.check_pair_rate_limit(
            "192.168.1.99",
            t0 + Duration::from_secs(PAIR_RATE_LIMIT_WINDOW_SECS + 1)
        ));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn expired_pending_pairing_is_pruned_and_unapprovable() {
        let tmp = std::env::temp_dir().join(format!("slatelink-expire-{}", uuid::Uuid::new_v4()));
        let cfg = ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            ..Default::default()
        };
        let state = AppState::new(cfg, false);
        let req = state.request_pairing("Old Phone", "test", "nonce-old", "192.168.1.50");
        {
            let mut inner = state.inner.lock();
            let entry = inner.pending_pairings.get_mut(&req.request_id).unwrap();
            entry.created_at = Utc::now() - chrono::Duration::seconds(PENDING_PAIRING_TTL_SECS + 5);
        }
        assert!(state.snapshot().pending_pairings.is_empty());
        assert!(state.approve_pairing(&req.request_id).is_none());
        assert!(state.reject_pairing(&req.request_id).is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
