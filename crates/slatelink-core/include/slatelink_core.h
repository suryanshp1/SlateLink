#ifndef SLATELINK_CORE_H
#define SLATELINK_CORE_H

#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SlateLinkHandle SlateLinkHandle;

/* Lifecycle */
SlateLinkHandle* slatelink_create(uint16_t port, bool usb_only);
bool slatelink_start(SlateLinkHandle* handle);
void slatelink_stop(SlateLinkHandle* handle);
void slatelink_free(SlateLinkHandle* handle);

/* State & Pairing (caller frees returned strings with slatelink_string_free) */
char* slatelink_snapshot_json(const SlateLinkHandle* handle);
void slatelink_string_free(char* ptr);

bool slatelink_approve_pairing(SlateLinkHandle* handle, const char* request_id);
bool slatelink_reject_pairing(SlateLinkHandle* handle, const char* request_id);
bool slatelink_revoke_device(SlateLinkHandle* handle, const char* device_id);
char* slatelink_rotate_pairing_nonce(SlateLinkHandle* handle);

/* Host Controls */
void slatelink_set_bind_mode(SlateLinkHandle* handle, bool usb_only);
bool slatelink_refresh_network(SlateLinkHandle* handle);
void slatelink_set_paused(SlateLinkHandle* handle, bool paused);
void slatelink_set_keep_awake(SlateLinkHandle* handle, bool enabled);
void slatelink_set_display_scale(SlateLinkHandle* handle, const char* preset);
void slatelink_set_capture_quality(SlateLinkHandle* handle, uint32_t max_width, uint32_t max_fps);
uint32_t slatelink_get_capture_max_width(const SlateLinkHandle* handle);
uint32_t slatelink_get_capture_max_fps(const SlateLinkHandle* handle);
bool slatelink_get_static_sharpen_enabled(const SlateLinkHandle* handle);
void slatelink_set_active_app(SlateLinkHandle* handle, const char* app_name);
void slatelink_set_virtual_display(SlateLinkHandle* handle, bool enabled, const char* placement);
void slatelink_set_static_sharpen(SlateLinkHandle* handle, bool enabled);
void slatelink_set_clipboard_sync(SlateLinkHandle* handle, bool enabled);
void slatelink_set_audio_stream(SlateLinkHandle* handle, bool enabled);
void slatelink_set_mute_local_speakers(SlateLinkHandle* handle, bool enabled);
void slatelink_set_app_menus(SlateLinkHandle* handle, const char* app_name, const char* menus_json);
void slatelink_set_windows(SlateLinkHandle* handle, const char* windows_json);
void slatelink_set_running_apps(SlateLinkHandle* handle, const char* apps_json);
void slatelink_set_capture_metrics(
    SlateLinkHandle* handle,
    const char* capture_backend,
    const char* hardware_encoder,
    double capture_to_net_ms,
    bool bonjour_advertised
);
void slatelink_set_virtual_display_id(SlateLinkHandle* handle, uint32_t display_id);
char* slatelink_capture_target_copy(const SlateLinkHandle* handle);

/* Hot-path zero-serialization frame push from ScreenCaptureKit / VideoToolbox */
bool slatelink_has_subscribers(const SlateLinkHandle* handle);
bool slatelink_should_capture_audio(const SlateLinkHandle* handle);
void slatelink_push_frame(
    SlateLinkHandle* handle,
    uint32_t width,
    uint32_t height,
    const uint8_t* data,
    size_t len,
    bool is_png
);
void slatelink_push_audio(
    SlateLinkHandle* handle,
    uint32_t sample_rate,
    uint32_t channels,
    const uint8_t* data,
    size_t len
);
void slatelink_push_sharpen_tile(
    SlateLinkHandle* handle,
    uint16_t x,
    uint16_t y,
    uint16_t tile_w,
    uint16_t tile_h,
    uint16_t full_w,
    uint16_t full_h,
    const uint8_t* data,
    size_t len
);
void slatelink_push_h264(
    SlateLinkHandle* handle,
    uint32_t width,
    uint32_t height,
    bool is_keyframe,
    const uint8_t* data,
    size_t len
);
bool slatelink_h264_requested(const SlateLinkHandle* handle);
char* slatelink_pop_pending_clipboard_image(SlateLinkHandle* handle);
void slatelink_set_update_check_opt_in(SlateLinkHandle* handle, bool enabled);
bool slatelink_activate_license(SlateLinkHandle* handle, const char* license_key);
void slatelink_clear_license(SlateLinkHandle* handle);

#ifdef __cplusplus
}
#endif

#endif /* SLATELINK_CORE_H */
