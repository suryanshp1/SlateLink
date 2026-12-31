use crate::config::{BindMode, ClientSurface, DisplayPlacement};
use crate::display::CaptureWindowInfo;
use crate::input::InputEvent;
use crate::macros::MacroDeck;
use serde::{Deserialize, Serialize};

/// Binary WebSocket frame header types.
/// Layout: [1 byte type][4 bytes BE width][4 bytes BE height][8 bytes BE host_ts_us][payload...]
pub const FRAME_TYPE_LIVE_JPEG: u8 = 0x01;
pub const FRAME_TYPE_STATIC_PNG_444: u8 = 0x02;
pub const FRAME_TYPE_CURSOR_STATE: u8 = 0x03;
pub const FRAME_TYPE_LIVE_PNG: u8 = 0x04;
/// Little-endian signed 16-bit PCM audio packet.
/// Header reuses the 17-byte layout: [type=0x05][sample_rate u32 BE][channels u32 BE][host_ts_us u64 BE][pcm_i16_le...]
pub const FRAME_TYPE_AUDIO_PCM_I16: u8 = 0x05;
/// Hardware VideoToolbox H.264 Annex-B Access Unit (bit 0 of flags = keyframe).
/// Header: [type=0x06][width u32 BE][height u32 BE][host_ts_us u64 BE][flags u8][annex_b_bytes...]
pub const FRAME_TYPE_H264_NALU: u8 = 0x06;
/// Cropped lossless 4:4:4 PNG sharpen tile composited onto the client canvas at (x, y).
/// Header (21 bytes): [type=0x07][x u16 BE][y u16 BE][w u16 BE][h u16 BE][full_w u16 BE][full_h u16 BE][host_ts_us u64 BE][png_bytes...]
pub const FRAME_TYPE_SHARPEN_TILE: u8 = 0x07;

pub const BINARY_HEADER_LEN: usize = 17;
pub const TILE_HEADER_LEN: usize = 21;

pub fn encode_binary_frame(
    frame_type: u8,
    width: u32,
    height: u32,
    host_ts_us: u64,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(BINARY_HEADER_LEN + payload.len());
    out.push(frame_type);
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&host_ts_us.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn encode_h264_frame(
    width: u32,
    height: u32,
    host_ts_us: u64,
    is_keyframe: bool,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(BINARY_HEADER_LEN + 1 + payload.len());
    out.push(FRAME_TYPE_H264_NALU);
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&host_ts_us.to_be_bytes());
    out.push(u8::from(is_keyframe));
    out.extend_from_slice(payload);
    out
}

#[allow(clippy::too_many_arguments)]
pub fn encode_sharpen_tile_frame(
    x: u16,
    y: u16,
    tile_w: u16,
    tile_h: u16,
    full_w: u16,
    full_h: u16,
    host_ts_us: u64,
    png_payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(TILE_HEADER_LEN + png_payload.len());
    out.push(FRAME_TYPE_SHARPEN_TILE);
    out.extend_from_slice(&x.to_be_bytes());
    out.extend_from_slice(&y.to_be_bytes());
    out.extend_from_slice(&tile_w.to_be_bytes());
    out.extend_from_slice(&tile_h.to_be_bytes());
    out.extend_from_slice(&full_w.to_be_bytes());
    out.extend_from_slice(&full_h.to_be_bytes());
    out.extend_from_slice(&host_ts_us.to_be_bytes());
    out.extend_from_slice(png_payload);
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClientViewport {
    pub width: u32,
    pub height: u32,
    pub dpr: f32,
    pub orientation: String, // "landscape" | "portrait"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningAppInfo {
    pub bundle_id: String,
    pub name: String,
    pub pid: i32,
    pub is_active: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Ping {
        client_ts_ms: f64,
    },
    SetSurface {
        surface: ClientSurface,
    },
    SetCaptureTarget {
        target: String,
    }, // "main" | "virtual" | "window:<id>"
    SetCaptureQuality {
        max_width: u32,
        max_fps: u32,
        #[serde(default)]
        h264_supported: bool,
    },
    SetClientViewport {
        width: u32,
        height: u32,
        #[serde(default = "default_dpr")]
        dpr: f32,
        #[serde(default)]
        orientation: String,
    },
    RunShortcut {
        name: String,
    },
    Input {
        event: InputEvent,
    },
    RunMacro {
        macro_id: String,
    },
    SystemAction {
        action: String,
        value: Option<f64>,
    },
    AppAction {
        action: String,
        bundle_id: String,
    }, // "activate" | "quit"
    ToggleOption {
        option: String,
        enabled: bool,
    },
    SetPlacement {
        placement: DisplayPlacement,
    },
    SetDisplayScale {
        scale_preset: String,
    }, // "larger" | "default" | "more_space"
    ClipboardPush {
        text: String,
    },
    ClipboardImagePush {
        data_url: String,
    },
    ClipboardPull,
    RequestKeyframe,
    WebRtcOffer {
        sdp: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Welcome {
        session_id: String,
        device_name: String,
        host_name: String,
        local_url: String,
        bind_mode: BindMode,
        bind_ip: String,
        transport_security: String,
        paused: bool,
        active_app: String,
        clipboard_enabled: bool,
        static_sharpen_enabled: bool,
        teleprompter_flip_h: bool,
        teleprompter_flip_v: bool,
        audio_supported: bool,
        audio_stream_enabled: bool,
        accessibility_trusted: bool,
        virtual_display_supported: bool,
        virtual_display_enabled: bool,
        display_placement: DisplayPlacement,
        display_scale_preset: String,
        keep_awake_enabled: bool,
        capture_max_width: u32,
        capture_max_fps: u32,
        capture_target: String,
        windows: Vec<CaptureWindowInfo>,
        running_apps: Vec<RunningAppInfo>,
        macro_deck: Box<MacroDeck>,
    },
    Pong {
        client_ts_ms: f64,
        host_ts_ms: u64,
        active_fps: u32,
        static_suppressed_frames: u64,
        sharp_frames_sent: u64,
        watchdog_auto_releases: u64,
        capture_source: String,
        hardware_encoder: String,
        accessibility_trusted: bool,
        paused: bool,
        rss_mb: f64,
        capture_to_net_ms: f64,
    },
    MacroDeckUpdated {
        macro_deck: Box<MacroDeck>,
    },
    WindowsUpdated {
        capture_target: String,
        windows: Vec<CaptureWindowInfo>,
    },
    RunningAppsUpdated {
        apps: Vec<RunningAppInfo>,
    },
    StateUpdated {
        clipboard_enabled: bool,
        static_sharpen_enabled: bool,
        teleprompter_flip_h: bool,
        teleprompter_flip_v: bool,
        virtual_display_enabled: bool,
        display_placement: DisplayPlacement,
        display_scale_preset: String,
        keep_awake_enabled: bool,
        capture_max_width: u32,
        capture_max_fps: u32,
        audio_stream_enabled: bool,
        mute_local_speakers: bool,
        paused: bool,
        capture_target: String,
    },
    ClipboardValue {
        enabled: bool,
        text: Option<String>,
        image_data_url: Option<String>,
        note: Option<String>,
    },
    Notice {
        level: String,
        message: String,
    },
    WebRtcAnswer {
        sdp: String,
        note: String,
    },
    Revoked {
        reason: String,
    },
}

fn default_dpr() -> f32 {
    2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_sharpen_tile_and_h264_headers() {
        let tile = encode_sharpen_tile_frame(12, 34, 200, 100, 1600, 900, 42, b"PNG");
        assert_eq!(tile[0], FRAME_TYPE_SHARPEN_TILE);
        assert_eq!(u16::from_be_bytes([tile[1], tile[2]]), 12);
        assert_eq!(u16::from_be_bytes([tile[3], tile[4]]), 34);
        assert_eq!(u16::from_be_bytes([tile[5], tile[6]]), 200);
        assert_eq!(u16::from_be_bytes([tile[7], tile[8]]), 100);
        assert_eq!(u16::from_be_bytes([tile[9], tile[10]]), 1600);
        assert_eq!(u16::from_be_bytes([tile[11], tile[12]]), 900);
        assert_eq!(u64::from_be_bytes(tile[13..21].try_into().unwrap()), 42);
        assert_eq!(&tile[21..], b"PNG");

        let nalu = encode_h264_frame(1920, 1080, 99, true, b"\x00\x00\x00\x01");
        assert_eq!(nalu[0], FRAME_TYPE_H264_NALU);
        assert_eq!(nalu[17], 1);
        assert_eq!(&nalu[18..], b"\x00\x00\x00\x01");
    }
}
