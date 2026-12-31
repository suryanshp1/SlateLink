use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostRuntimeMetrics {
    pub rss_mb: f64,
    pub idle_rss_slo_mb: u32,
    pub active_rss_slo_mb: u32,
    pub capture_backend: String,
    pub hardware_encoder: String,
    pub last_capture_to_net_ms: f64,
    pub actual_fps: u32,
    pub audio_streaming_active: bool,
    pub bonjour_advertised: bool,
}

impl Default for HostRuntimeMetrics {
    fn default() -> Self {
        Self {
            rss_mb: current_rss_mb(),
            idle_rss_slo_mb: 25,
            active_rss_slo_mb: 55,
            capture_backend: "synthetic_workspace".to_string(),
            hardware_encoder: "png_preview".to_string(),
            last_capture_to_net_ms: 0.0,
            actual_fps: 0,
            audio_streaming_active: false,
            bonjour_advertised: false,
        }
    }
}

/// Reads actual resident memory size (RSS) of the current process via macOS Mach `task_info`.
pub fn current_rss_mb() -> f64 {
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct MachTaskBasicInfo {
            virtual_size: u64,
            resident_size: u64,
            resident_size_max: u64,
            user_time: [i32; 2],
            system_time: [i32; 2],
            policy: i32,
            suspend_count: i32,
        }
        extern "C" {
            static mach_task_self_: u32;
            fn task_info(
                target_task: u32,
                flavor: i32,
                task_info_out: *mut MachTaskBasicInfo,
                task_info_out_cnt: *mut u32,
            ) -> i32;
        }
        const MACH_TASK_BASIC_INFO: i32 = 20;
        let mut info = MachTaskBasicInfo {
            virtual_size: 0,
            resident_size: 0,
            resident_size_max: 0,
            user_time: [0; 2],
            system_time: [0; 2],
            policy: 0,
            suspend_count: 0,
        };
        let mut count =
            (std::mem::size_of::<MachTaskBasicInfo>() / std::mem::size_of::<u32>()) as u32;
        let kr = unsafe { task_info(mach_task_self_, MACH_TASK_BASIC_INFO, &mut info, &mut count) };
        if kr == 0 {
            return (info.resident_size as f64) / (1024.0 * 1024.0);
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_positive_rss_on_macos() {
        let mb = current_rss_mb();
        #[cfg(target_os = "macos")]
        assert!(mb > 0.5 && mb < 4096.0, "unexpected rss: {}", mb);
        #[cfg(not(target_os = "macos"))]
        assert!(mb >= 0.0);
    }
}
