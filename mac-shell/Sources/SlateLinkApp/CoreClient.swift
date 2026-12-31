import Foundation
import CSlateLink

/// Adapter isolating all `CSlateLink` C ABI pointer/C-string conversions and JSON coders
/// behind a safe Swift API, keeping `SlateLinkBridge` focused on UI state coordination.
final class SlateLinkCoreClient: @unchecked Sendable {
    private let lock = NSLock()
    private var rawHandle: OpaquePointer?
    private let decoder = JSONDecoder()
    private let encoder = JSONEncoder()

    init(port: UInt16 = 0, usbOnly: Bool = false) {
        self.rawHandle = slatelink_create(port, usbOnly)
    }

    deinit {
        shutdown()
    }

    private var handle: OpaquePointer? {
        lock.withLock { rawHandle }
    }

    func start() -> Bool {
        guard let h = handle else { return false }
        return slatelink_start(h)
    }

    func shutdown() {
        let h: OpaquePointer? = lock.withLock {
            let current = rawHandle
            rawHandle = nil
            return current
        }
        if let h = h {
            slatelink_free(h)
        }
    }

    func fetchSnapshot() -> HostSnapshotModel? {
        guard let h = handle, let ptr = slatelink_snapshot_json(h) else { return nil }
        defer { slatelink_string_free(ptr) }
        guard let data = String(cString: ptr).data(using: .utf8) else { return nil }
        return lock.withLock { try? decoder.decode(HostSnapshotModel.self, from: data) }
    }

    func hasSubscribers() -> Bool {
        guard let h = handle else { return false }
        return slatelink_has_subscribers(h)
    }

    func shouldCaptureAudio() -> Bool {
        guard let h = handle else { return false }
        return slatelink_should_capture_audio(h)
    }

    func pushFrame(width: UInt32, height: UInt32, data: Data, isPng: Bool) {
        guard let h = handle else { return }
        data.withUnsafeBytes { ptr in
            if let base = ptr.baseAddress?.assumingMemoryBound(to: UInt8.self) {
                slatelink_push_frame(h, width, height, base, data.count, isPng)
            }
        }
    }

    func pushAudio(sampleRate: UInt32, channels: UInt32, data: Data) {
        guard let h = handle else { return }
        data.withUnsafeBytes { ptr in
            if let base = ptr.baseAddress?.assumingMemoryBound(to: UInt8.self) {
                slatelink_push_audio(h, sampleRate, channels, base, data.count)
            }
        }
    }

    func pushSharpenTile(x: UInt16, y: UInt16, tileW: UInt16, tileH: UInt16, fullW: UInt16, fullH: UInt16, data: Data) {
        guard let h = handle else { return }
        data.withUnsafeBytes { ptr in
            if let base = ptr.baseAddress?.assumingMemoryBound(to: UInt8.self) {
                slatelink_push_sharpen_tile(h, x, y, tileW, tileH, fullW, fullH, base, data.count)
            }
        }
    }

    func pushH264(width: UInt32, height: UInt32, isKeyframe: Bool, data: Data) {
        guard let h = handle else { return }
        data.withUnsafeBytes { ptr in
            if let base = ptr.baseAddress?.assumingMemoryBound(to: UInt8.self) {
                slatelink_push_h264(h, width, height, isKeyframe, base, data.count)
            }
        }
    }

    func h264Requested() -> Bool {
        guard let h = handle else { return false }
        return slatelink_h264_requested(h)
    }

    func popPendingClipboardImage() -> String? {
        guard let h = handle, let ptr = slatelink_pop_pending_clipboard_image(h) else { return nil }
        defer { slatelink_string_free(ptr) }
        return String(cString: ptr)
    }

    func setUpdateCheckOptIn(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_update_check_opt_in(h, enabled)
    }

    func activateLicense(_ key: String) -> Bool {
        guard let h = handle else { return false }
        return key.withCString { slatelink_activate_license(h, $0) }
    }

    func clearLicense() {
        guard let h = handle else { return }
        slatelink_clear_license(h)
    }

    func captureQuality() -> (maxWidth: Int, maxFps: Int) {
        guard let h = handle else { return (1600, 60) }
        return (Int(slatelink_get_capture_max_width(h)), Int(slatelink_get_capture_max_fps(h)))
    }

    func staticSharpenEnabled() -> Bool {
        guard let h = handle else { return true }
        return slatelink_get_static_sharpen_enabled(h)
    }

    func captureTarget() -> String? {
        guard let h = handle, let ptr = slatelink_capture_target_copy(h) else { return nil }
        defer { slatelink_string_free(ptr) }
        return String(cString: ptr)
    }

    func refreshNetwork() -> Bool {
        guard let h = handle else { return false }
        return slatelink_refresh_network(h)
    }

    func setActiveApp(_ name: String) {
        guard let h = handle else { return }
        name.withCString { slatelink_set_active_app(h, $0) }
    }

    func setAppMenus(appName: String, items: [MenuBarScraper.ScrapedMacro]) {
        guard let h = handle,
              let data = lock.withLock({ try? encoder.encode(items) }),
              let json = String(data: data, encoding: .utf8)
        else { return }
        appName.withCString { appPtr in
            json.withCString { jsonPtr in
                slatelink_set_app_menus(h, appPtr, jsonPtr)
            }
        }
    }

    func setWindows(_ windows: [WindowListItem]) {
        guard let h = handle,
              let data = lock.withLock({ try? encoder.encode(windows) }),
              let json = String(data: data, encoding: .utf8)
        else { return }
        json.withCString { slatelink_set_windows(h, $0) }
    }

    func setCaptureMetrics(backend: String, encoderLabel: String, ms: Double, bonjourAdvertised: Bool) {
        guard let h = handle else { return }
        backend.withCString { bPtr in
            encoderLabel.withCString { ePtr in
                slatelink_set_capture_metrics(h, bPtr, ePtr, ms, bonjourAdvertised)
            }
        }
    }

    func approvePairing(_ requestId: String) {
        guard let h = handle else { return }
        requestId.withCString { _ = slatelink_approve_pairing(h, $0) }
    }

    func rejectPairing(_ requestId: String) {
        guard let h = handle else { return }
        requestId.withCString { _ = slatelink_reject_pairing(h, $0) }
    }

    func revokeDevice(_ deviceId: String) {
        guard let h = handle else { return }
        deviceId.withCString { _ = slatelink_revoke_device(h, $0) }
    }

    func rotatePairingNonce() {
        guard let h = handle, let ptr = slatelink_rotate_pairing_nonce(h) else { return }
        slatelink_string_free(ptr)
    }

    func setKeepAwake(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_keep_awake(h, enabled)
    }

    func setDisplayScale(_ preset: String) {
        guard let h = handle else { return }
        preset.withCString { slatelink_set_display_scale(h, $0) }
    }

    func setCaptureQuality(maxWidth: UInt32, maxFps: UInt32) {
        guard let h = handle else { return }
        slatelink_set_capture_quality(h, maxWidth, maxFps)
    }

    func setRunningApps(_ apps: [RunningAppPayload]) {
        guard let h = handle,
              let data = lock.withLock({ try? encoder.encode(apps) }),
              let json = String(data: data, encoding: .utf8)
        else { return }
        json.withCString { slatelink_set_running_apps(h, $0) }
    }

    func setBindMode(usbOnly: Bool) {
        guard let h = handle else { return }
        slatelink_set_bind_mode(h, usbOnly)
    }

    func setVirtualDisplayID(_ id: UInt32) {
        guard let h = handle else { return }
        slatelink_set_virtual_display_id(h, id)
    }

    func setVirtualDisplay(enabled: Bool, placement: String) {
        guard let h = handle else { return }
        placement.withCString { slatelink_set_virtual_display(h, enabled, $0) }
    }

    func setStaticSharpen(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_static_sharpen(h, enabled)
    }

    func setClipboardSync(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_clipboard_sync(h, enabled)
    }

    func setAudioStream(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_audio_stream(h, enabled)
    }

    func setMuteLocalSpeakers(_ enabled: Bool) {
        guard let h = handle else { return }
        slatelink_set_mute_local_speakers(h, enabled)
    }

    func setPaused(_ paused: Bool) {
        guard let h = handle else { return }
        slatelink_set_paused(h, paused)
    }
}
