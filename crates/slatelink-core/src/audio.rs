use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioCapability {
    pub backend: String,
    pub process_tap_supported: bool,
    pub driverless: bool,
    pub supports_local_mute: bool,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub codec: String,
    pub note: String,
}

impl AudioCapability {
    pub fn probe() -> Self {
        let (major, minor) = detect_macos_version();
        let process_tap_supported = major > 14 || (major == 14 && minor >= 2);
        if process_tap_supported {
            Self {
                backend: "Core Audio Process Tap".to_string(),
                process_tap_supported: true,
                driverless: true,
                supports_local_mute: true,
                sample_rate_hz: 48_000,
                channels: 2,
                codec: "Opus 128 kbps (20 ms)".to_string(),
                note: format!(
                    "macOS {}.{} supports CATapMuteBehavior for driverless system audio and local speaker muting.",
                    major, minor
                ),
            }
        } else {
            Self {
                backend: "ScreenCaptureKit Audio Fallback".to_string(),
                process_tap_supported: false,
                driverless: true,
                supports_local_mute: false,
                sample_rate_hz: 48_000,
                channels: 2,
                codec: "Opus 128 kbps (20 ms)".to_string(),
                note: format!(
                    "macOS {}.{} detected; Core Audio Process Tap requires 14.2+. Using ScreenCaptureKit fallback.",
                    major, minor
                ),
            }
        }
    }
}

pub fn detect_macos_version() -> (u32, u32) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
        {
            if let Ok(s) = String::from_utf8(output.stdout) {
                let mut parts = s.trim().split('.');
                let maj = parts.next().and_then(|p| p.parse().ok()).unwrap_or(15);
                let min = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
                return (maj, min);
            }
        }
    }
    (15, 0)
}
