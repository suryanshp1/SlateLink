use crate::session::AppState;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use std::collections::HashMap;
use std::net::SocketAddr;

/// Extracts a bearer token from `Authorization: Bearer <token>` (case-insensitive per RFC 6750)
/// or falls back to `?token=`.
pub fn extract_bearer_or_query(headers: &HeaderMap, q: &HashMap<String, String>) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some((scheme, tok)) = auth.trim().split_once(' ') {
            let trimmed = tok.trim();
            if scheme.eq_ignore_ascii_case("bearer") && !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    q.get("token").cloned()
}

pub fn is_allowed_loopback_host(host: &str, port: u16) -> bool {
    let h = host.trim();
    h == format!("127.0.0.1:{port}")
        || h == format!("localhost:{port}")
        || h == format!("[::1]:{port}")
        || h == "127.0.0.1"
        || h == "localhost"
        || h == "[::1]"
}

pub fn is_allowed_loopback_origin(origin: &str, port: u16) -> bool {
    let o = origin.trim();
    o == format!("http://127.0.0.1:{port}")
        || o == format!("http://localhost:{port}")
        || o == format!("http://[::1]:{port}")
}

pub fn require_loopback(addr: SocketAddr, headers: &HeaderMap, port: u16) -> Option<Response> {
    if !addr.ip().is_loopback() {
        return Some(
            (
                StatusCode::FORBIDDEN,
                Json(
                    serde_json::json!({ "error": "host control endpoints restricted to loopback" }),
                ),
            )
                .into_response(),
        );
    }
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        if !is_allowed_loopback_host(host, port) {
            return Some(
                (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "invalid Host header" })),
                )
                    .into_response(),
            );
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_loopback_origin(origin, port) {
            return Some(
                (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "cross-origin loopback request blocked" })),
                )
                    .into_response(),
            );
        }
    }
    None
}

pub fn is_same_host_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true; // Non-browser clients omit Origin
    };
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let o = origin.trim();
    let h = host.trim();
    o == format!("http://{h}") || o == format!("https://{h}")
}

/// Axum extractor enforcing loopback + Host/Origin anti-DNS-rebinding checks once
/// for all `/api/host/*` routes instead of repeating the guard inside every handler.
pub struct LoopbackGuard;

impl FromRequestParts<AppState> for LoopbackGuard {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(ConnectInfo(addr)) = parts.extensions.get::<ConnectInfo<SocketAddr>>() else {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "missing peer address" })),
            )
                .into_response());
        };
        let port = state.inner.lock().config.port;
        if let Some(rejection) = require_loopback(*addr, &parts.headers, port) {
            return Err(rejection);
        }
        Ok(LoopbackGuard)
    }
}
