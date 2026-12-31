use super::guards::is_same_host_origin;
use super::set_display_placement;
use crate::config::ClientSurface;
use crate::input::{check_accessibility_trusted, InputActionKind, InputEvent};
use crate::protocol::{ClientMessage, ServerMessage};
use crate::session::{unix_ts_ms, ActiveSession, AppState};
use crate::ws::{
    compute_accept_key, read_frame, write_binary, write_close, write_ping, write_pong, write_text,
    HyperIo, WsFrame,
};
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};
use tracing::warn;

enum WsOutMsg {
    Text(Arc<str>),
    Binary(Arc<Vec<u8>>),
    Pong(Vec<u8>),
}

struct WsSessionGuard {
    state: AppState,
    session_id: String,
}

impl Drop for WsSessionGuard {
    fn drop(&mut self) {
        self.state.active_ws_count.fetch_sub(1, Ordering::Relaxed);
        self.state
            .inner
            .lock()
            .active_sessions
            .remove(&self.session_id);
        self.state
            .input_state
            .lock()
            .last_input_warning_ts
            .remove(&self.session_id);
    }
}

pub async fn ws_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    req: Request,
) -> Response {
    if !is_same_host_origin(req.headers()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "cross-origin WebSocket rejected" })),
        )
            .into_response();
    }
    let key = match req
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
    {
        Some(k) => k.to_string(),
        None => {
            return (StatusCode::BAD_REQUEST, "missing Sec-WebSocket-Key").into_response();
        }
    };

    let token = q.get("token").cloned().unwrap_or_default();
    let ip = addr.ip().to_string();
    let trusted = state.verify_device_token(&token, &ip);
    let accept = compute_accept_key(&key);

    let on_upgrade = hyper::upgrade::on(req);
    let state_clone = state.clone();

    tokio::spawn(async move {
        let upgraded = match on_upgrade.await {
            Ok(u) => u,
            Err(e) => {
                warn!("websocket upgrade failed: {}", e);
                return;
            }
        };
        let io = HyperIo(upgraded);
        let (reader, mut writer) = tokio::io::split(io);

        let Some(device) = trusted else {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                write_close(&mut writer, 4001, "unauthorized"),
            )
            .await;
            return;
        };

        let session_id = uuid::Uuid::new_v4().to_string();
        state_clone.active_ws_count.fetch_add(1, Ordering::Relaxed);
        let _guard = WsSessionGuard {
            state: state_clone.clone(),
            session_id: session_id.clone(),
        };

        let welcome = {
            let mut inner = state_clone.inner.lock();
            inner.active_sessions.insert(
                session_id.clone(),
                ActiveSession {
                    session_id: session_id.clone(),
                    device_id: device.device_id.clone(),
                    device_name: device.device_name.clone(),
                    client_ip: ip.clone(),
                    surface: ClientSurface::Display,
                    connected_at: Utc::now(),
                    last_rtt_ms: 0.0,
                    input_events_count: 0,
                },
            );
            ServerMessage::Welcome {
                session_id: session_id.clone(),
                device_name: device.device_name.clone(),
                host_name: inner.config.host_name.clone(),
                local_url: format!(
                    "http://{}.local:{}",
                    inner.config.host_local_slug(),
                    inner.config.port
                ),
                bind_mode: inner.config.bind_mode,
                bind_ip: inner.bind_ip.to_string(),
                transport_security: AppState::transport_security_label(
                    inner.config.bind_mode,
                    inner.bind_ip,
                )
                .to_string(),
                paused: inner.paused,
                active_app: inner.active_app.clone(),
                clipboard_enabled: inner.config.clipboard_sync_enabled,
                static_sharpen_enabled: inner.config.static_sharpen_enabled,
                teleprompter_flip_h: inner.config.teleprompter_flip_h,
                teleprompter_flip_v: inner.config.teleprompter_flip_v,
                audio_supported: inner.audio_capability.process_tap_supported,
                audio_stream_enabled: inner.config.audio_stream_enabled,
                accessibility_trusted: check_accessibility_trusted(),
                virtual_display_supported: inner.virtual_display_probe.supported,
                virtual_display_enabled: inner.config.virtual_display_enabled,
                display_placement: inner.config.display_placement,
                display_scale_preset: inner.config.display_scale_preset.clone(),
                keep_awake_enabled: inner.config.keep_awake_enabled,
                capture_max_width: inner.capture_max_width,
                capture_max_fps: inner.capture_max_fps,
                capture_target: inner.capture_target.clone(),
                windows: inner.windows.clone(),
                running_apps: inner.running_apps.clone(),
                macro_deck: Box::new(inner.current_macro_deck()),
            }
        };

        if let Ok(json) = serde_json::to_string(&welcome) {
            if tokio::time::timeout(Duration::from_secs(2), write_text(&mut writer, &json))
                .await
                .is_err()
            {
                return;
            }
        }

        // Send initial frame immediately so display is never blank on connect.
        state_clone.maybe_emit_synthetic_frame(true);
        if let Some(pkt) = state_clone.last_frame_packet() {
            if tokio::time::timeout(Duration::from_secs(2), write_binary(&mut writer, &pkt))
                .await
                .is_err()
            {
                return;
            }
        }

        let (out_tx, mut out_rx) = mpsc::channel::<WsOutMsg>(64);
        let last_rx_ms = Arc::new(AtomicU64::new(unix_ts_ms()));
        let surface_wants_frames = Arc::new(AtomicBool::new(true));
        let session_wants_audio = Arc::new(AtomicBool::new(false));

        let writer_state = state_clone.clone();
        let writer_session_id = session_id.clone();
        let writer_last_rx = Arc::clone(&last_rx_ms);
        let writer_wants_frames = Arc::clone(&surface_wants_frames);
        let writer_wants_audio = Arc::clone(&session_wants_audio);
        let mut frame_rx = state_clone.frame_tx.subscribe();
        frame_rx.borrow_and_update();
        let mut audio_rx = state_clone.audio_tx.subscribe();
        let mut ctrl_rx = state_clone.control_tx.subscribe();
        let mut shutdown_rx = state_clone.shutdown_tx.subscribe();

        let mut writer_task = tokio::spawn(async move {
            let mut keepalive = tokio::time::interval(Duration::from_secs(3));
            keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            keepalive.tick().await;

            loop {
                tokio::select! {
                    biased;
                    _ = shutdown_rx.changed() => {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(2),
                            write_close(&mut writer, 1001, "host shutdown"),
                        ).await;
                        break;
                    }
                    maybe_out = out_rx.recv() => {
                        let Some(msg) = maybe_out else { break; };
                        let write_res = match msg {
                            WsOutMsg::Text(ref json) => {
                                tokio::time::timeout(Duration::from_secs(3), write_text(&mut writer, json)).await
                            }
                            WsOutMsg::Binary(ref pkt) => {
                                tokio::time::timeout(Duration::from_secs(2), write_binary(&mut writer, pkt)).await
                            }
                            WsOutMsg::Pong(ref data) => {
                                tokio::time::timeout(Duration::from_secs(2), write_pong(&mut writer, data)).await
                            }
                        };
                        if !matches!(write_res, Ok(Ok(()))) {
                            break;
                        }
                    }
                    res = ctrl_rx.recv() => {
                        match res {
                            Ok(evt) => {
                                if !matches!(
                                    tokio::time::timeout(Duration::from_secs(3), write_text(&mut writer, &evt.json)).await,
                                    Ok(Ok(()))
                                ) {
                                    break;
                                }
                                if evt.is_revoked {
                                    let still_exists = writer_state.inner.lock().active_sessions.contains_key(&writer_session_id);
                                    if !still_exists {
                                        let _ = tokio::time::timeout(
                                            Duration::from_secs(2),
                                            write_close(&mut writer, 4001, "revoked"),
                                        ).await;
                                        break;
                                    }
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                // Never miss a revocation dropped during broadcast lag.
                                let still_exists = writer_state
                                    .inner
                                    .lock()
                                    .active_sessions
                                    .contains_key(&writer_session_id);
                                if !still_exists {
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(2),
                                        write_close(&mut writer, 4001, "revoked"),
                                    )
                                    .await;
                                    break;
                                }
                                continue;
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                    res = frame_rx.changed() => {
                        if res.is_err() {
                            break;
                        }
                        if !writer_wants_frames.load(Ordering::Relaxed) {
                            frame_rx.borrow_and_update();
                            continue;
                        }
                        let maybe_pkt = frame_rx.borrow_and_update().clone();
                        if let Some(pkt) = maybe_pkt {
                            if !matches!(
                                tokio::time::timeout(Duration::from_secs(2), write_binary(&mut writer, &pkt)).await,
                                Ok(Ok(()))
                            ) {
                                break;
                            }
                        }
                    }
                    res = audio_rx.recv() => {
                        match res {
                            Ok(pkt) => {
                                if !writer_wants_audio.load(Ordering::Relaxed) {
                                    continue;
                                }
                                if !matches!(
                                    tokio::time::timeout(Duration::from_secs(1), write_binary(&mut writer, &pkt)).await,
                                    Ok(Ok(()))
                                ) {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                // Never miss a revocation dropped during broadcast lag.
                                let still_exists = writer_state
                                    .inner
                                    .lock()
                                    .active_sessions
                                    .contains_key(&writer_session_id);
                                if !still_exists {
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(2),
                                        write_close(&mut writer, 4001, "revoked"),
                                    )
                                    .await;
                                    break;
                                }
                                continue;
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                    _ = keepalive.tick() => {
                        let idle_ms = unix_ts_ms().saturating_sub(writer_last_rx.load(Ordering::Relaxed));
                        if idle_ms > 12_000 {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(1),
                                write_close(&mut writer, 1001, "timeout"),
                            ).await;
                            break;
                        }
                        if idle_ms >= 3_000
                            && !matches!(
                                tokio::time::timeout(Duration::from_secs(2), write_ping(&mut writer, b"sl")).await,
                                Ok(Ok(()))
                            )
                        {
                            break;
                        }
                    }
                }
            }
        });

        let reader_state = state_clone.clone();
        let reader_session_id = session_id.clone();
        let reader_last_rx = Arc::clone(&last_rx_ms);
        let reader_wants_frames = Arc::clone(&surface_wants_frames);
        let reader_wants_audio = Arc::clone(&session_wants_audio);
        let reader_out_tx = out_tx.clone();

        let mut reader_task = tokio::spawn(async move {
            let mut buf_reader = tokio::io::BufReader::with_capacity(16 * 1024, reader);
            loop {
                match read_frame(&mut buf_reader).await {
                    Ok(Some(WsFrame::Text(txt))) => {
                        reader_last_rx.store(unix_ts_ms(), Ordering::Relaxed);
                        if let Ok(client_msg) = serde_json::from_str::<ClientMessage>(&txt) {
                            if let ClientMessage::ToggleOption {
                                ref option,
                                enabled,
                            } = client_msg
                            {
                                if option == "audio_stream" {
                                    reader_wants_audio.store(enabled, Ordering::Relaxed);
                                }
                            }
                            if let ClientMessage::SetSurface { surface } = client_msg {
                                let wants_frames = matches!(
                                    surface,
                                    ClientSurface::Display | ClientSurface::Touch
                                );
                                reader_wants_frames.store(wants_frames, Ordering::Relaxed);
                                if let Some(sess) = reader_state
                                    .inner
                                    .lock()
                                    .active_sessions
                                    .get_mut(&reader_session_id)
                                {
                                    sess.surface = surface;
                                }
                                if wants_frames {
                                    if let Some(pkt) = reader_state.last_frame_packet() {
                                        let _ = reader_out_tx.try_send(WsOutMsg::Binary(pkt));
                                    }
                                }
                                continue;
                            }
                            if let Some(reply) = handle_client_message_async(
                                &reader_state,
                                &reader_session_id,
                                client_msg,
                            )
                            .await
                            {
                                if let Ok(json) = serde_json::to_string(&reply) {
                                    let _ = reader_out_tx.try_send(WsOutMsg::Text(Arc::from(json)));
                                }
                            }
                        }
                    }
                    Ok(Some(WsFrame::Ping(data))) => {
                        reader_last_rx.store(unix_ts_ms(), Ordering::Relaxed);
                        let _ = reader_out_tx.try_send(WsOutMsg::Pong(data));
                    }
                    Ok(Some(WsFrame::Pong(_))) | Ok(Some(WsFrame::Binary(_))) => {
                        reader_last_rx.store(unix_ts_ms(), Ordering::Relaxed);
                    }
                    Ok(Some(WsFrame::Close(_, _))) | Ok(None) | Err(_) => break,
                }
            }
        });

        tokio::select! {
            _ = &mut reader_task => writer_task.abort(),
            _ = &mut writer_task => reader_task.abort(),
        }
    });

    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header("Sec-WebSocket-Accept", accept)
        .body(axum::body::Body::empty())
        .unwrap()
}

fn key_event(key: String, modifiers: Vec<String>) -> InputEvent {
    InputEvent {
        kind: InputActionKind::KeyPress,
        x: 0.0,
        y: 0.0,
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
        key: Some(key),
        text: None,
        modifiers,
    }
}

async fn handle_client_message_async(
    state: &AppState,
    session_id: &str,
    msg: ClientMessage,
) -> Option<ServerMessage> {
    match msg {
        ClientMessage::ClipboardPush { text } => handle_clipboard_push(state, text).await,
        ClientMessage::ClipboardPull => handle_clipboard_pull(state).await,
        other => handle_client_message(state, session_id, other),
    }
}

async fn handle_clipboard_push(state: &AppState, text: String) -> Option<ServerMessage> {
    let enabled = {
        let mut inner = state.inner.lock();
        if !inner.config.clipboard_sync_enabled {
            false
        } else {
            inner.clipboard_text = text.clone();
            true
        }
    };
    if !enabled {
        return Some(ServerMessage::ClipboardValue {
            enabled: false,
            text: None,
            image_data_url: None,
            note: Some("Clipboard sync is off for privacy. Enable it first.".to_string()),
        });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = tokio::task::spawn_blocking(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("pbcopy")
                .stdin(std::process::Stdio::piped())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
            }
        })
        .await;
    }
    Some(ServerMessage::Notice {
        level: "info".to_string(),
        message: "Clipboard updated on Mac".to_string(),
    })
}

async fn handle_clipboard_pull(state: &AppState) -> Option<ServerMessage> {
    let (enabled, fallback_text, image_data_url) = {
        let inner = state.inner.lock();
        if !inner.config.clipboard_sync_enabled {
            (false, String::new(), None)
        } else {
            (
                true,
                inner.clipboard_text.clone(),
                inner.clipboard_image_data_url.clone(),
            )
        }
    };
    if !enabled {
        return Some(ServerMessage::ClipboardValue {
            enabled: false,
            text: None,
            image_data_url: None,
            note: Some("Clipboard sync is off for privacy. Enable it first.".to_string()),
        });
    }
    #[allow(unused_mut)]
    let mut text = fallback_text;
    #[cfg(target_os = "macos")]
    {
        if let Ok(Some(os_text)) = tokio::task::spawn_blocking(|| {
            std::process::Command::new("pbpaste")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        })
        .await
        {
            text = os_text;
        }
    }
    Some(ServerMessage::ClipboardValue {
        enabled: true,
        text: Some(text),
        image_data_url,
        note: None,
    })
}

fn handle_client_message(
    state: &AppState,
    session_id: &str,
    msg: ClientMessage,
) -> Option<ServerMessage> {
    match msg {
        ClientMessage::Ping { client_ts_ms } => {
            let watchdog_auto_releases = state.input_state.lock().watchdog.auto_releases;
            let inner = state.inner.lock();
            let now = Instant::now();
            Some(ServerMessage::Pong {
                client_ts_ms,
                host_ts_ms: unix_ts_ms(),
                active_fps: AppState::measured_fps(&inner, now),
                static_suppressed_frames: state
                    .frame_counters
                    .static_suppressed_frames
                    .load(Ordering::Relaxed),
                sharp_frames_sent: state
                    .frame_counters
                    .sharp_frames_sent
                    .load(Ordering::Relaxed),
                watchdog_auto_releases,
                capture_source: inner.capture_source.clone(),
                hardware_encoder: inner.hardware_encoder.clone(),
                accessibility_trusted: check_accessibility_trusted(),
                paused: inner.paused,
                rss_mb: crate::metrics::current_rss_mb(),
                capture_to_net_ms: inner.last_capture_to_net_ms,
            })
        }
        ClientMessage::SetSurface { surface } => {
            if let Some(sess) = state.inner.lock().active_sessions.get_mut(session_id) {
                sess.surface = surface;
            }
            None
        }
        ClientMessage::SetCaptureTarget { target } => {
            state.set_capture_target(&target);
            None
        }
        ClientMessage::SetCaptureQuality {
            max_width,
            max_fps,
            h264_supported,
        } => {
            state.set_h264_requested(h264_supported);
            state.set_capture_quality(max_width, max_fps);
            None
        }
        ClientMessage::SetClientViewport {
            width,
            height,
            dpr,
            orientation,
        } => {
            state.set_client_viewport(crate::protocol::ClientViewport {
                width,
                height,
                dpr,
                orientation,
            });
            None
        }
        ClientMessage::RunShortcut { name } => handle_run_shortcut(&name),
        ClientMessage::Input { mut event } => {
            let (allow, virtual_display_id, is_virtual) = {
                let inner = state.inner.lock();
                (
                    inner.config.allow_input_injection,
                    inner.virtual_display_id,
                    inner.capture_target == "virtual",
                )
            };
            if event.target_display_id.is_none() && is_virtual {
                event.target_display_id = virtual_display_id;
            }
            let (_, warn_msg) = state.inject_input(session_id, &event, allow, true);
            if let Some(sess) = state.inner.lock().active_sessions.get_mut(session_id) {
                sess.input_events_count += 1;
            }
            warn_msg.map(|message| ServerMessage::Notice {
                level: "warn".to_string(),
                message,
            })
        }
        ClientMessage::RunMacro { macro_id } => {
            let found = state
                .current_macro_deck()
                .buttons
                .into_iter()
                .find(|b| b.id == macro_id)?;
            let ev = key_event(found.key, found.modifiers);
            let allow = state.inner.lock().config.allow_input_injection;
            let (res, warn_msg) = state.inject_input(session_id, &ev, allow, false);
            if !res.applied_os {
                return warn_msg.map(|message| ServerMessage::Notice {
                    level: "warn".to_string(),
                    message,
                });
            }
            None
        }
        ClientMessage::SystemAction { action, value } => {
            handle_system_action(state, session_id, &action, value)
        }
        ClientMessage::AppAction { action, bundle_id } => {
            handle_app_action(&action, &bundle_id)
        }
        ClientMessage::SetDisplayScale { scale_preset } => {
            state.set_display_scale_preset(&scale_preset);
            None
        }
        ClientMessage::ToggleOption { option, enabled } => {
            state.update_config_and_broadcast(|cfg| match option.as_str() {
                "clipboard_sync" => cfg.clipboard_sync_enabled = enabled,
                "static_sharpen" => cfg.static_sharpen_enabled = enabled,
                "flip_h" => cfg.teleprompter_flip_h = enabled,
                "flip_v" => cfg.teleprompter_flip_v = enabled,
                "virtual_display" => cfg.virtual_display_enabled = enabled,
                "keep_awake" => cfg.keep_awake_enabled = enabled,
                "audio_stream" => cfg.audio_stream_enabled = enabled,
                "mute_local_speakers" => cfg.mute_local_speakers = enabled,
                _ => {}
            });
            None
        }
        ClientMessage::SetPlacement { placement } => {
            set_display_placement(state, placement);
            None
        }
        ClientMessage::ClipboardImagePush { data_url } => {
            handle_clipboard_image_push(state, data_url)
        }
        ClientMessage::ClipboardPush { .. } | ClientMessage::ClipboardPull => None,
        ClientMessage::RequestKeyframe => {
            state.maybe_emit_synthetic_frame(true);
            None
        }
        ClientMessage::WebRtcOffer { .. } => Some(ServerMessage::WebRtcAnswer {
            sdp: String::new(),
            note: "Path A Binary WebSocket streaming is active; str0m WebRTC media track requires external crate link.".to_string(),
        }),
    }
}

fn is_safe_bundle_id(bundle_id: &str) -> bool {
    !bundle_id.is_empty()
        && bundle_id.len() <= 160
        && !bundle_id.starts_with('-')
        && bundle_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn handle_app_action(action: &str, bundle_id: &str) -> Option<ServerMessage> {
    if !is_safe_bundle_id(bundle_id) {
        return Some(ServerMessage::Notice {
            level: "warn".to_string(),
            message: "Invalid app identifier.".to_string(),
        });
    }
    let bid = bundle_id.to_string();
    match action {
        "activate" => {
            #[cfg(target_os = "macos")]
            tokio::task::spawn_blocking(move || {
                let _ = std::process::Command::new("open")
                    .args(["-b", &bid])
                    .output();
            });
            #[cfg(not(target_os = "macos"))]
            let _ = &bid;
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: "Switched app on Mac".to_string(),
            })
        }
        "quit" => {
            #[cfg(target_os = "macos")]
            tokio::task::spawn_blocking(move || {
                let _ = std::process::Command::new("osascript")
                    .args([
                        "-e",
                        "on run argv",
                        "-e",
                        "tell application id (item 1 of argv) to quit",
                        "-e",
                        "end run",
                        &bid,
                    ])
                    .output();
            });
            #[cfg(not(target_os = "macos"))]
            let _ = &bid;
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: "Quit requested on Mac".to_string(),
            })
        }
        _ => Some(ServerMessage::Notice {
            level: "warn".to_string(),
            message: format!("Unsupported app action: {}", action),
        }),
    }
}

fn is_safe_shortcut_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 80
        && !trimmed.starts_with('-')
        && trimmed.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '&' | '(' | ')')
        })
}

fn handle_run_shortcut(name: &str) -> Option<ServerMessage> {
    let clean = name.trim();
    if !is_safe_shortcut_name(clean) {
        return Some(ServerMessage::Notice {
            level: "warn".to_string(),
            message: "Invalid Apple Shortcut name.".to_string(),
        });
    }
    #[cfg(target_os = "macos")]
    {
        let shortcut = clean.to_string();
        tokio::task::spawn_blocking(move || {
            let _ = std::process::Command::new("/usr/bin/shortcuts")
                .args(["run", &shortcut])
                .output();
        });
    }
    Some(ServerMessage::Notice {
        level: "info".to_string(),
        message: format!("Ran Shortcut: {}", clean),
    })
}

fn handle_system_action(
    state: &AppState,
    session_id: &str,
    action: &str,
    value: Option<f64>,
) -> Option<ServerMessage> {
    match action {
        "set_volume" => {
            let pct = value.unwrap_or(50.0).clamp(0.0, 100.0).round() as i32;
            #[cfg(target_os = "macos")]
            tokio::task::spawn_blocking(move || {
                let code = format!("set volume output volume {}", pct);
                let _ = std::process::Command::new("osascript")
                    .arg("-e")
                    .arg(code)
                    .output();
            });
            let _ = pct;
            None
        }
        "screenshot" | "lock_screen" | "brightness_up" | "brightness_down" => {
            let (key, mods) = match action {
                "screenshot" => ("4", vec!["cmd", "shift"]),
                "lock_screen" => ("q", vec!["ctrl", "cmd"]),
                "brightness_up" => ("brightness_up", vec![]),
                "brightness_down" => ("brightness_down", vec![]),
                _ => unreachable!(),
            };
            let ev = key_event(
                key.to_string(),
                mods.into_iter().map(String::from).collect(),
            );
            let allow = state.inner.lock().config.allow_input_injection;
            let (res, warn_msg) = state.inject_input(session_id, &ev, allow, false);
            if !res.applied_os {
                return Some(ServerMessage::Notice {
                    level: "warn".to_string(),
                    message: warn_msg
                        .unwrap_or_else(|| "Could not inject macOS shortcut.".to_string()),
                });
            }
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: format!("Triggered {}", action.replace('_', " ")),
            })
        }
        "mission_control" | "app_expose" | "launchpad" | "spotlight" | "app_switcher"
        | "show_desktop" => {
            let ev = InputEvent {
                kind: InputActionKind::Gesture,
                x: 0.0,
                y: 0.0,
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
                gesture_name: Some(action.to_string()),
                key: None,
                text: None,
                modifiers: Vec::new(),
            };
            let allow = state.inner.lock().config.allow_input_injection;
            let (res, warn_msg) = state.inject_input(session_id, &ev, allow, false);
            if !res.applied_os {
                return Some(ServerMessage::Notice {
                    level: "warn".to_string(),
                    message: warn_msg.unwrap_or_else(|| {
                        "Grant Accessibility permission to run system actions.".to_string()
                    }),
                });
            }
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: format!("Triggered {}", action.replace('_', " ")),
            })
        }
        "sleep_mac" => {
            #[cfg(target_os = "macos")]
            tokio::task::spawn_blocking(|| {
                let _ = std::process::Command::new("pmset").arg("sleepnow").output();
            });
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: "Putting Mac to sleep…".to_string(),
            })
        }
        "mute" | "vol_up" | "vol_down" | "play_pause" | "prev_track" | "next_track" => {
            let script = match action {
                "mute" => {
                    Some("set volume output muted (not (output muted of (get volume settings)))")
                }
                "vol_up" => {
                    Some("set volume output volume ((output volume of (get volume settings)) + 6)")
                }
                "vol_down" => {
                    Some("set volume output volume ((output volume of (get volume settings)) - 6)")
                }
                "play_pause" => Some("tell application \"Music\" to playpause"),
                "prev_track" => Some("tell application \"Music\" to previous track"),
                "next_track" => Some("tell application \"Music\" to next track"),
                _ => None,
            };
            #[cfg(target_os = "macos")]
            if let Some(code) = script {
                let code_owned = code.to_string();
                tokio::task::spawn_blocking(move || {
                    let _ = std::process::Command::new("osascript")
                        .arg("-e")
                        .arg(code_owned)
                        .output();
                });
            }
            let _ = script;
            Some(ServerMessage::Notice {
                level: "info".to_string(),
                message: format!("Triggered {}", action.replace('_', " ")),
            })
        }
        _ => Some(ServerMessage::Notice {
            level: "warn".to_string(),
            message: format!("Unsupported system action: {}", action),
        }),
    }
}

fn handle_clipboard_image_push(state: &AppState, data_url: String) -> Option<ServerMessage> {
    let mut inner = state.inner.lock();
    if !inner.config.clipboard_sync_enabled {
        return Some(ServerMessage::ClipboardValue {
            enabled: false,
            text: None,
            image_data_url: None,
            note: Some("Clipboard sync is off for privacy. Enable it first.".to_string()),
        });
    }
    let safe_mime = data_url.starts_with("data:image/png;base64,")
        || data_url.starts_with("data:image/jpeg;base64,")
        || data_url.starts_with("data:image/webp;base64,")
        || data_url.starts_with("data:image/gif;base64,");
    if safe_mime && data_url.len() <= 4 * 1024 * 1024 {
        inner.clipboard_image_data_url = Some(data_url.clone());
        inner.pending_clipboard_image = Some(data_url);
        Some(ServerMessage::Notice {
            level: "info".to_string(),
            message: "Image sent to Mac clipboard".to_string(),
        })
    } else {
        Some(ServerMessage::Notice {
            level: "warn".to_string(),
            message: "Only PNG, JPEG, WebP, or GIF images up to 4 MB are allowed".to_string(),
        })
    }
}
