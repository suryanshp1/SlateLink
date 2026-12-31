use super::guards::{extract_bearer_or_query, LoopbackGuard};
use crate::qr::render_qr_svg;
use crate::session::{AppState, PairingStatus};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Instant;
use tracing::{info, warn};

pub async fn api_health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "slatelink" }))
}

pub async fn api_info(State(state): State<AppState>) -> Json<serde_json::Value> {
    let snap = state.snapshot();
    Json(serde_json::json!({
        "host_name": snap.host_name,
        "local_url": snap.local_url,
        "host_fingerprint": snap.host_fingerprint,
        "bind_mode": snap.bind_mode,
        "bind_ip": snap.bind_ip,
        "transport_security": snap.transport_security,
        "paused": snap.paused,
        "port": snap.port,
        "virtual_display_supported": snap.virtual_display_probe.supported,
        "virtual_display_enabled": snap.virtual_display_enabled,
        "display_placement": snap.display_placement,
        "display_scale_preset": snap.display_scale_preset,
        "keep_awake_enabled": snap.keep_awake_enabled,
        "pairing_expires_in_secs": snap.pairing_expires_in_secs,
        "audio_backend": snap.audio_capability.backend,
        "process_tap_supported": snap.audio_capability.process_tap_supported,
        "accessibility_trusted": snap.accessibility_trusted,
        "capture_source": snap.capture_source,
        "path_a": snap.quic_status.path_a_active,
        "path_b_ready": snap.quic_status.path_b_ready,
    }))
}

pub async fn api_qr_svg(State(state): State<AppState>) -> Response {
    let payload = {
        let inner = state.inner.lock();
        let url = format!("http://{}:{}", inner.bind_ip, inner.config.port);
        inner.security.pairing_qr_payload(&url)
    };
    let svg = render_qr_svg(&payload);
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        svg,
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct PairRequestBody {
    device_name: String,
    #[serde(default)]
    client_nonce: String,
}

#[derive(Serialize)]
struct PairRequestResponse {
    request_id: String,
    sas_code: String,
    status: PairingStatus,
    token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_nonce: Option<String>,
}

pub async fn api_pair_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<PairRequestBody>,
) -> Response {
    let ip = addr.ip().to_string();
    if !state.check_pair_rate_limit(&ip, Instant::now()) {
        warn!(ip = %ip, "pairing request rate limited");
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "60")],
            Json(serde_json::json!({ "error": "too many pairing requests; wait 60 seconds" })),
        )
            .into_response();
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("Browser")
        .to_string();
    let generated_nonce = if body.client_nonce.is_empty() {
        Some(uuid::Uuid::new_v4().to_string())
    } else {
        None
    };
    let nonce = generated_nonce.clone().unwrap_or(body.client_nonce);
    let pending = state.request_pairing(&body.device_name, &ua, &nonce, &ip);
    info!(device = %pending.device_name, sas = %pending.sas_code, ip = %ip, status = ?pending.status, "pairing requested");
    Json(PairRequestResponse {
        request_id: pending.request_id,
        sas_code: pending.sas_code,
        status: pending.status,
        token: pending.issued_token,
        client_nonce: generated_nonce,
    })
    .into_response()
}

pub async fn api_pair_status(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(id) = q.get("id") else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing id" })),
        )
            .into_response();
    };
    let Some(nonce) = q.get("nonce").filter(|n| !n.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing nonce" })),
        )
            .into_response();
    };
    match state.verify_pairing_status(id, nonce) {
        Some(p) => Json(serde_json::json!({
            "request_id": p.request_id,
            "status": p.status,
            "token": p.issued_token,
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "not found or invalid nonce" })),
        )
            .into_response(),
    }
}

pub async fn api_list_files(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    let Some(tok) = extract_bearer_or_query(&headers, &q) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "missing token" })),
        )
            .into_response();
    };
    let ip = addr.ip().to_string();
    if state.verify_device_token(&tok, &ip).is_none() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid token" })),
        )
            .into_response();
    }
    let files = state.inner.lock().recent_files.clone();
    Json(files).into_response()
}

pub async fn api_host_snapshot(_guard: LoopbackGuard, State(state): State<AppState>) -> Response {
    Json(state.snapshot()).into_response()
}

#[derive(Deserialize)]
pub struct RequestIdBody {
    request_id: String,
}

pub async fn api_host_approve(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<RequestIdBody>,
) -> Response {
    match state.approve_pairing(&body.request_id) {
        Some(p) => Json(serde_json::json!({ "status": p.status, "request_id": p.request_id }))
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "not found" })),
        )
            .into_response(),
    }
}

pub async fn api_host_reject(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<RequestIdBody>,
) -> Response {
    match state.reject_pairing(&body.request_id) {
        Some(p) => Json(serde_json::json!({ "status": p.status, "request_id": p.request_id }))
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "not found" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct DeviceIdBody {
    device_id: String,
}

pub async fn api_host_revoke(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<DeviceIdBody>,
) -> Response {
    let ok = state.revoke_device(&body.device_id);
    Json(serde_json::json!({ "revoked": ok })).into_response()
}

#[derive(Deserialize)]
pub struct ActiveAppBody {
    app_name: String,
}

pub async fn api_host_active_app(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<ActiveAppBody>,
) -> Response {
    state.set_active_app(&body.app_name);
    Json(serde_json::json!({ "active_app": body.app_name })).into_response()
}

pub async fn api_host_windows(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(windows): Json<Vec<crate::display::CaptureWindowInfo>>,
) -> Response {
    let count = windows.len();
    state.set_windows(windows);
    Json(serde_json::json!({ "count": count })).into_response()
}

#[derive(Deserialize)]
pub struct AppMenusBody {
    app_name: String,
    items: Vec<crate::macros::MacroButton>,
}

pub async fn api_host_app_menus(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<AppMenusBody>,
) -> Response {
    let count = body.items.len();
    state.set_ax_menus(&body.app_name, body.items);
    Json(serde_json::json!({ "count": count })).into_response()
}

pub async fn api_host_rotate_pair(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
) -> Response {
    let _ = state.rotate_pairing_nonce();
    let snap = state.snapshot();
    Json(serde_json::json!({
        "qr_payload": snap.qr_payload,
        "pairing_expires_in_secs": snap.pairing_expires_in_secs
    }))
    .into_response()
}

pub async fn api_host_running_apps(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(apps): Json<Vec<crate::protocol::RunningAppInfo>>,
) -> Response {
    let count = apps.len();
    state.set_running_apps(apps);
    Json(serde_json::json!({ "count": count })).into_response()
}

#[derive(Deserialize)]
pub struct LicenseBody {
    license_key: Option<String>,
    clear: Option<bool>,
}

pub async fn api_host_license(
    _guard: LoopbackGuard,
    State(state): State<AppState>,
    Json(body): Json<LicenseBody>,
) -> Response {
    if body.clear.unwrap_or(false) {
        state.clear_license();
        return Json(serde_json::json!({ "tier": "trial_14_day" })).into_response();
    }
    let Some(key) = body.license_key.as_deref() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing license_key" })),
        )
            .into_response();
    };
    match state.activate_license(key, &crate::DEFAULT_VENDOR_ED25519_PUBKEY) {
        Ok(tier) => Json(serde_json::json!({ "activated": true, "tier": tier })).into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}
