use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindMode {
    LanWifi,
    UsbOnlyLoopback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayPlacement {
    Left,
    Right,
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamCodec {
    Hevc,
    H264,
    MjpegHybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientSurface {
    Display,
    Touch,
    Trackpad,
    Deck,
    Files,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SloTargets {
    pub capture_to_net_p50_ms: u32,
    pub browser_glass_to_glass_p50_ms: u32,
    pub usb_glass_to_glass_p50_ms: u32,
    pub idle_rss_mb: u32,
    pub active_rss_mb: u32,
    pub reconnect_timeout_ms: u32,
    pub static_sharpen_delay_ms: u32,
    pub stylus_watchdog_ms: u32,
}

impl Default for SloTargets {
    fn default() -> Self {
        Self {
            capture_to_net_p50_ms: 10,
            browser_glass_to_glass_p50_ms: 35,
            usb_glass_to_glass_p50_ms: 15,
            idle_rss_mb: 25,
            active_rss_mb: 55,
            reconnect_timeout_ms: 2000,
            static_sharpen_delay_ms: 150,
            stylus_watchdog_ms: 100,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicenseStatus {
    pub tier: String,
    pub trial_days_remaining: u32,
    pub offline_verified: bool,
    pub telemetry_enabled: bool,
    pub cloud_relay_enabled: bool,
    #[serde(default)]
    pub license_key: Option<String>,
    #[serde(default)]
    pub updates_until_unix: Option<i64>,
}

impl Default for LicenseStatus {
    fn default() -> Self {
        Self {
            tier: "trial_14_day".to_string(),
            trial_days_remaining: 14,
            offline_verified: true,
            telemetry_enabled: false,
            cloud_relay_enabled: false,
            license_key: None,
            updates_until_unix: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host_name: String,
    pub port: u16,
    pub bind_mode: BindMode,
    pub selected_interface: Option<String>,
    pub virtual_display_enabled: bool,
    pub display_placement: DisplayPlacement,
    #[serde(default = "default_scale_preset")]
    pub display_scale_preset: String,
    #[serde(default)]
    pub keep_awake_enabled: bool,
    pub hidpi_scale: u8,
    pub target_fps: u32,
    pub max_bitrate_mbps: u32,
    pub preferred_codec: StreamCodec,
    pub static_sharpen_enabled: bool,
    pub static_sharpen_delay_ms: u32,
    pub clipboard_sync_enabled: bool,
    pub audio_stream_enabled: bool,
    pub mute_local_speakers: bool,
    pub teleprompter_flip_h: bool,
    pub teleprompter_flip_v: bool,
    pub allow_input_injection: bool,
    pub update_check_opt_in: bool,
    pub data_dir: PathBuf,
    pub download_dir: PathBuf,
    pub max_upload_bytes: usize,
    pub slos: SloTargets,
    pub license: LicenseStatus,
}

fn default_scale_preset() -> String {
    "default".to_string()
}

impl Default for ServerConfig {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let data_dir = PathBuf::from(&home).join("Library/Application Support/SlateLink");
        let download_dir = PathBuf::from(&home).join("Downloads/SlateLink");
        let host_name = detect_host_name();
        Self {
            host_name,
            port: 8420,
            bind_mode: BindMode::LanWifi,
            selected_interface: None,
            virtual_display_enabled: false,
            display_placement: DisplayPlacement::Right,
            display_scale_preset: default_scale_preset(),
            keep_awake_enabled: false,
            hidpi_scale: 2,
            target_fps: 60,
            max_bitrate_mbps: 25,
            preferred_codec: StreamCodec::MjpegHybrid,
            static_sharpen_enabled: true,
            static_sharpen_delay_ms: 150,
            clipboard_sync_enabled: false, // Privacy-first: strictly opt-in per PRD
            audio_stream_enabled: false,
            mute_local_speakers: false,
            teleprompter_flip_h: false,
            teleprompter_flip_v: false,
            allow_input_injection: true,
            update_check_opt_in: false,
            data_dir,
            download_dir,
            max_upload_bytes: 250 * 1024 * 1024, // 250 MB per file over local LAN
            slos: SloTargets::default(),
            license: LicenseStatus::default(),
        }
    }
}

pub fn write_file_atomic_owner_only(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent directory")
    })?;
    std::fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("state"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp_path)?
        };
        #[cfg(not(unix))]
        let mut file = std::fs::File::create(&tmp_path)?;

        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res
}

impl ServerConfig {
    pub fn load_or_default(data_dir: Option<PathBuf>) -> Self {
        let mut cfg = Self::default();
        if let Some(dir) = data_dir {
            cfg.data_dir = dir;
        }
        let path = cfg.data_dir.join("config.json");
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<ServerConfig>(&raw) {
                return parsed;
            }
        }
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = self.data_dir.join("config.json");
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        write_file_atomic_owner_only(&path, json.as_bytes())?;
        set_owner_only_permissions(&path);
        Ok(())
    }

    pub fn host_local_slug(&self) -> String {
        let mut slug = String::new();
        for ch in self.host_name.chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
            } else if !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
        }
        let trimmed = slug.trim_matches('-').to_string();
        if trimmed.is_empty() {
            "mac".to_string()
        } else {
            trimmed
        }
    }
}

fn detect_host_name() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc == 0 {
        if let Some(end) = buf.iter().position(|&b| b == 0) {
            let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            if !s.is_empty() {
                return s.trim_end_matches(".local").to_string();
            }
        }
    }
    "MacBook".to_string()
}

pub fn set_owner_only_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o600);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}
