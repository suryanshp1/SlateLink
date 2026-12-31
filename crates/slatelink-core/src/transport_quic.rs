use serde::{Deserialize, Serialize};

/// Path B transport readiness profile (QUIC/WebTransport + WebCodecs).
/// The PRD specifies short-lived (<=14-day) ECDSA certs matching browser
/// `serverCertificateHashes` constraints with instant fallback to Path A.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuicTransportStatus {
    pub path_a_active: String,
    pub path_b_ready: bool,
    pub path_b_engine: String,
    pub cert_rotation_days: u32,
    pub usb_tunnel_hints: Vec<String>,
    pub fallback_reason: String,
}

impl Default for QuicTransportStatus {
    fn default() -> Self {
        Self {
            path_a_active: "axum HTTP + RFC 6455 Binary WebSocket (Hybrid JPEG + 4:4:4 PNG Sharpen)".to_string(),
            path_b_ready: false,
            path_b_engine: "quinn QUIC / WebTransport + WebCodecs (Path B)".to_string(),
            cert_rotation_days: 14,
            usb_tunnel_hints: vec![
                "Android USB-C: adb reverse tcp:8420 tcp:8420".to_string(),
                "iOS/iPadOS USB-C: usbmuxd forward localhost:8420 -> mac:8420".to_string(),
            ],
            fallback_reason: "Path A active for universal zero-install HTTP LAN browsers without self-signed HTTPS prompts. Enable Path B when shipping ECDSA rcgen + WebCodecs native/PWA build.".to_string(),
        }
    }
}
