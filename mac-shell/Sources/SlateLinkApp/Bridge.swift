import Foundation
import AppKit
import CoreGraphics
import CoreImage
import IOKit.pwr_mgt
import Network
import ServiceManagement
import os

struct HostSnapshotModel: Decodable, Equatable {
    struct PairingItem: Decodable, Identifiable, Equatable {
        let request_id: String
        let device_name: String
        let client_ip: String
        let sas_code: String
        var id: String { request_id }
    }
    struct SessionItem: Decodable, Identifiable, Equatable {
        let session_id: String
        let device_id: String
        let device_name: String
        let client_ip: String
        let surface: String
        var id: String { session_id }
    }
    struct TrustedItem: Decodable, Identifiable, Equatable {
        let device_id: String
        let device_name: String
        let last_ip: String
        var id: String { device_id }
    }
    struct ProbeModel: Decodable, Equatable {
        let supported: Bool
        let note: String
    }
    struct AudioModel: Decodable, Equatable {
        let backend: String
        let process_tap_supported: Bool
        let note: String
    }
    struct DiagnosticsModel: Decodable, Equatable {
        let ap_isolation_hint: String
        let vpn_detected: Bool
        let virtual_adapters_filtered: Int
    }
    struct MetricsModel: Decodable, Equatable {
        let rss_mb: Double
        let idle_rss_slo_mb: Int
        let active_rss_slo_mb: Int
        let capture_backend: String
        let hardware_encoder: String
        let last_capture_to_net_ms: Double
        let actual_fps: UInt32
        let bonjour_advertised: Bool
    }
    struct RunningAppItem: Decodable, Identifiable, Equatable {
        let bundle_id: String
        let name: String
        let pid: Int32
        let is_active: Bool
        var id: String { "\(bundle_id)-\(pid)" }
    }

    struct ClientViewportModel: Decodable, Equatable {
        let width: Int
        let height: Int
        let dpr: Float
        let orientation: String
    }

    let host_name: String
    let server_url: String
    let local_url: String
    let qr_payload: String
    let host_fingerprint: String
    let bind_ip: String
    let port: UInt16
    let bind_mode: String
    let transport_security: String
    let paused: Bool
    let active_app: String
    let capture_source: String
    let capture_target: String
    let accessibility_trusted: Bool
    let virtual_display_probe: ProbeModel
    let audio_capability: AudioModel
    let diagnostics: DiagnosticsModel
    let metrics: MetricsModel
    let virtual_display_id: UInt32?
    let client_viewport: ClientViewportModel?
    let h264_requested: Bool
    let trial_days_remaining: Int
    let license_tier: String
    let license_updates_until_unix: Int64?
    let update_check_opt_in: Bool
    let pending_pairings: [PairingItem]
    let active_sessions: [SessionItem]
    let trusted_devices: [TrustedItem]
    let frames_sent: UInt64
    let sharp_frames_sent: UInt64
    let static_suppressed_frames: UInt64
    let watchdog_auto_releases: UInt64
    let virtual_display_enabled: Bool
    let display_placement: String
    let display_scale_preset: String
    let keep_awake_enabled: Bool
    let pairing_expires_in_secs: UInt64
    let capture_max_width: UInt32
    let capture_max_fps: UInt32
    let static_sharpen_enabled: Bool
    let clipboard_sync_enabled: Bool
    let audio_stream_enabled: Bool
    let mute_local_speakers: Bool
    let running_apps: [RunningAppItem]
}

@MainActor
final class SlateLinkBridge: ObservableObject {
    @Published var snapshot: HostSnapshotModel?
    @Published var qrImage: NSImage?
    @Published var statusLine: String = "Starting…"
    @Published var screenRecordingGranted: Bool = MediaEngine.screenRecordingGranted
    @Published var accessibilityGranted: Bool = MediaEngine.accessibilityGranted
    @Published var isPaused: Bool = false
    @Published var launchAtLogin: Bool = false
    @Published var launchAtLoginError: String?
    @Published var keepAwakeActive: Bool = false
    @Published var pairingCountdownSecs: UInt64 = 600
    @Published var audioTapActive: Bool = false
    @Published var licenseFeedback: String?

    private let core: SlateLinkCoreClient
    private var pollTimer: Timer?
    private var countdownTimer: Timer?
    private var currentPollInterval: TimeInterval = 0.75
    private var sleepAssertionID: IOPMAssertionID = 0
    private var hasSleepAssertion: Bool = false
    private var lastRunningApps: [RunningAppPayload] = []
    private var lastRunningAppsPush: Date = .distantPast
    private let virtualDisplay = VirtualDisplayManager()
    private let bonjour = BonjourPublisher()
    private let pathMonitor = NWPathMonitor()
    private let pathQueue = DispatchQueue(label: "com.slatelink.netpath", qos: .utility)
    private let bgQueue = DispatchQueue(label: "com.slatelink.bridge-bg", qos: .utility)
    private var isFetchingSnapshot = false
    private var allowVirtualDisplaySync = false
    private var didStartBonjour = false
    private var pendingRefreshAfterFetch = false
    private nonisolated static let qrContext = CIContext()
    private var mediaEngine: MediaEngine?
    private var audioTapEngine: AudioTapEngine?
    private let audioTapActiveFlag = OSAllocatedUnfairLock(initialState: false)
    private var lastQrPayload: String = ""
    private var lastTrustedIDs: [String] = []
    private var hadActiveSessions = false
    private var lastActiveApp: String = ""
    private var lastPermissionCheck: Date = .distantPast
    private var isShutDown = false
    private let pausedFlag = OSAllocatedUnfairLock(initialState: false)
    private let sharpenFlag = OSAllocatedUnfairLock(initialState: true)

    var statusSummary: String {
        if isPaused {
            return "Paused"
        }
        guard let snap = snapshot else {
            return statusLine
        }
        if !screenRecordingGranted {
            return "Demo preview (grant Screen)"
        }
        let count = snap.active_sessions.count
        if count > 0 {
            return count == 1 ? "In use by \(snap.active_sessions[0].device_name)" : "In use by \(count) devices"
        }
        return "Ready to connect"
    }

    var formattedPairingCountdown: String {
        let m = pairingCountdownSecs / 60
        let s = pairingCountdownSecs % 60
        return String(format: "%d:%02d", m, s)
    }

    var missingPermissionsCount: Int {
        (screenRecordingGranted ? 0 : 1) + (accessibilityGranted ? 0 : 1)
    }

    init() {
        // Port 0 honors persisted config.json port (defaults to 8420).
        core = SlateLinkCoreClient(port: 0, usbOnly: false)
        if core.start() {
            statusLine = "Running"
            let initialSharpen = core.staticSharpenEnabled()
            sharpenFlag.withLock { $0 = initialSharpen }
        } else {
            statusLine = "Failed to bind server port"
        }

        if #available(macOS 13.0, *) {
            launchAtLogin = SMAppService.mainApp.status == .enabled
        }

        audioTapEngine = AudioTapEngine(
            onAudio: { [weak self] sampleRate, channels, data in
                self?.core.pushAudio(sampleRate: sampleRate, channels: channels, data: data)
            },
            shouldCapture: { [weak self] in
                guard let self = self else { return false }
                return self.core.shouldCaptureAudio()
            }
        )

        mediaEngine = MediaEngine(
            onFrame: { [weak self] w, h, data, isPng, _ in
                self?.core.pushFrame(width: w, height: h, data: data, isPng: isPng)
            },
            onSharpenTile: { [weak self] x, y, tw, th, fw, fh, data in
                self?.core.pushSharpenTile(x: x, y: y, tileW: tw, tileH: th, fullW: fw, fullH: fh, data: data)
            },
            onH264: { [weak self] w, h, isKeyframe, data in
                self?.core.pushH264(width: w, height: h, isKeyframe: isKeyframe, data: data)
            },
            onAudio: { [weak self] sampleRate, channels, data in
                self?.core.pushAudio(sampleRate: sampleRate, channels: channels, data: data)
            },
            onActiveApp: { [weak self] name in
                Task { @MainActor in
                    self?.syncFrontmostApp(name)
                }
            },
            onWindowsUpdated: { [weak self] windows in
                self?.core.setWindows(windows)
            },
            onMetrics: { [weak self] backend, encoder, ms in
                guard let self = self else { return }
                self.core.setCaptureMetrics(
                    backend: backend,
                    encoderLabel: encoder,
                    ms: ms,
                    bonjourAdvertised: self.bonjour.isPublished
                )
            },
            shouldEncode: { [weak self] in
                guard let self = self else { return false }
                if self.pausedFlag.withLock({ $0 }) {
                    return false
                }
                return self.core.hasSubscribers()
            },
            shouldEncodeH264: { [weak self] in
                guard let self = self else { return false }
                return self.core.h264Requested()
            },
            shouldCaptureAudio: { [weak self] in
                guard let self = self else { return false }
                return self.core.shouldCaptureAudio()
            },
            externalAudioActive: { [weak self] in
                guard let self = self else { return false }
                return self.audioTapActiveFlag.withLock { $0 }
            },
            shouldSharpen: { [weak self] in
                guard let self = self else { return false }
                return self.sharpenFlag.withLock { $0 }
            },
            getCaptureQuality: { [weak self] in
                guard let self = self else { return (1600, 60) }
                return self.core.captureQuality()
            }
        )
        mediaEngine?.startCaptureLoop()
        startNetworkAndWakeObservers()
        schedulePollTimer(interval: 1.5)
        countdownTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self = self, !self.isShutDown else { return }
                if self.pairingCountdownSecs > 0 {
                    self.pairingCountdownSecs -= 1
                } else {
                    self.refresh()
                }
            }
        }
        // Kick off initial snapshot, QR generation, Keychain write, Bonjour, and running apps
        // asynchronously so app startup never blocks WindowServer or first-click handling.
        DispatchQueue.main.async { [weak self] in
            guard let self = self, !self.isShutDown else { return }
            self.refresh()
            self.syncRunningApps(force: true)
        }
        // Defer private CGVirtualDisplay creation until after initial window presentation.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in
            guard let self = self, !self.isShutDown else { return }
            self.allowVirtualDisplaySync = true
            if let snap = self.snapshot {
                self.syncVirtualDisplayFromSnapshot(snap)
            }
        }
    }

    private func startNetworkAndWakeObservers() {
        pathMonitor.pathUpdateHandler = { [weak self] _ in
            Task { @MainActor in
                self?.handleNetworkOrWakeChange()
            }
        }
        pathMonitor.start(queue: pathQueue)

        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(handleDidWake),
            name: NSWorkspace.didWakeNotification,
            object: nil
        )
    }

    @objc private func handleDidWake() {
        Task { @MainActor in
            self.handleNetworkOrWakeChange()
        }
    }

    private func handleNetworkOrWakeChange() {
        guard !isShutDown else { return }
        let ipChanged = core.refreshNetwork()
        refresh()
        if ipChanged, let snap = snapshot, snap.bind_mode != "usb_only_loopback" {
            bonjour.start(name: snap.host_name, port: Int(snap.port), fingerprint: snap.host_fingerprint)
        }
    }

    func shutdown() {
        guard !isShutDown else { return }
        isShutDown = true
        pollTimer?.invalidate()
        pollTimer = nil
        countdownTimer?.invalidate()
        countdownTimer = nil
        releaseSleepAssertion()
        pathMonitor.cancel()
        NSWorkspace.shared.notificationCenter.removeObserver(self, name: NSWorkspace.didWakeNotification, object: nil)
        bonjour.stop()
        audioTapEngine?.stop()
        audioTapEngine = nil
        audioTapActiveFlag.withLock { $0 = false }
        mediaEngine?.stop()
        mediaEngine = nil
        virtualDisplay.destroy()
        // Wait for any in-flight background snapshot/permission call before freeing the core handle.
        bgQueue.sync {}
        core.shutdown()
    }

    deinit {
        pollTimer?.invalidate()
        countdownTimer?.invalidate()
        if hasSleepAssertion {
            IOPMAssertionRelease(sleepAssertionID)
        }
        pathMonitor.cancel()
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        bonjour.stop()
        if !isShutDown {
            mediaEngine?.stop()
            virtualDisplay.destroy()
            core.shutdown()
        }
    }

    private func syncFrontmostApp(_ name: String) {
        if name != lastActiveApp {
            lastActiveApp = name
            core.setActiveApp(name)
            syncRunningApps(force: true)
            let expectedApp = name
            // Scrape Accessibility menu bar off MainActor so slow apps never hitch the UI.
            Task.detached(priority: .utility) { [weak self] in
                let scraped = MenuBarScraper.scrapeFrontmostApp()
                guard !scraped.items.isEmpty else { return }
                await MainActor.run { [weak self] in
                    guard let self = self, !self.isShutDown,
                          self.lastActiveApp == expectedApp
                    else { return }
                    self.core.setAppMenus(appName: scraped.appName, items: scraped.items)
                }
            }
        }
    }

    func refreshPermissions(force: Bool = false) {
        let now = Date()
        if !force && now.timeIntervalSince(lastPermissionCheck) < 10.0 {
            return
        }
        lastPermissionCheck = now
        bgQueue.async { [weak self] in
            let screenGranted = MediaEngine.screenRecordingGranted
            let axGranted = MediaEngine.accessibilityGranted
            Task { @MainActor in
                guard let self = self, !self.isShutDown else { return }
                if self.screenRecordingGranted != screenGranted {
                    self.screenRecordingGranted = screenGranted
                }
                if self.accessibilityGranted != axGranted {
                    self.accessibilityGranted = axGranted
                }
                self.mediaEngine?.setCachedScreenRecordingGranted(screenGranted)
            }
        }
    }

    func refresh() {
        guard !isShutDown else { return }
        if isFetchingSnapshot {
            pendingRefreshAfterFetch = true
            return
        }
        isFetchingSnapshot = true
        let coreRef = self.core
        bgQueue.async { [weak self] in
            let decoded = coreRef.fetchSnapshot()
            let target = coreRef.captureTarget()
            Task { @MainActor in
                guard let self = self, !self.isShutDown else { return }
                self.isFetchingSnapshot = false
                if let decoded = decoded {
                    self.applySnapshot(decoded, captureTarget: target)
                }
                if self.pendingRefreshAfterFetch {
                    self.pendingRefreshAfterFetch = false
                    self.refresh()
                }
            }
        }
    }

    private func applySnapshot(_ decoded: HostSnapshotModel, captureTarget: String?) {
        if self.snapshot != decoded {
            self.snapshot = decoded
        }
        if !didStartBonjour && decoded.bind_mode != "usb_only_loopback" {
            didStartBonjour = true
            bonjour.start(name: decoded.host_name, port: Int(decoded.port), fingerprint: decoded.host_fingerprint)
        }
        if isPaused != decoded.paused {
            isPaused = decoded.paused
            pausedFlag.withLock { $0 = decoded.paused }
        }
        sharpenFlag.withLock { $0 = decoded.static_sharpen_enabled }
        if pairingCountdownSecs != decoded.pairing_expires_in_secs {
            pairingCountdownSecs = decoded.pairing_expires_in_secs
        }
        syncKeepAwakeAssertion(decoded.keep_awake_enabled)
        if allowVirtualDisplaySync {
            syncVirtualDisplayFromSnapshot(decoded)
        }
        syncAudioTapState(decoded)
        drainPendingClipboardImage(enabled: decoded.clipboard_sync_enabled)
        syncRunningApps(force: false)
        // Adaptive polling: fast while pairing or streaming, light while idle.
        let busy = !decoded.active_sessions.isEmpty || !decoded.pending_pairings.isEmpty
        schedulePollTimer(interval: busy ? 0.75 : 2.0)
        mediaEngine?.syncCaptureQualityIfChanged()
        // Re-check TCC sparingly (every >=10s) only while a permission is still missing.
        if !screenRecordingGranted || !accessibilityGranted {
            refreshPermissions()
        }
        if decoded.qr_payload != lastQrPayload {
            let payload = decoded.qr_payload
            lastQrPayload = payload
            bgQueue.async { [weak self] in
                guard let self = self else { return }
                let img = self.generateQRCode(from: payload)
                Task { @MainActor in
                    guard !self.isShutDown, self.lastQrPayload == payload else { return }
                    self.qrImage = img
                }
            }
        }
        // Persist trusted device IDs in macOS Keychain off the main thread when list changes.
        let currentIDs = decoded.trusted_devices.map(\.device_id)
        if currentIDs != lastTrustedIDs {
            lastTrustedIDs = currentIDs
            bgQueue.async {
                KeychainStore.saveTrustedDeviceIDs(currentIDs)
            }
        }
        // Sync capture target selected by browser clients to SCStream
        if let target = captureTarget {
            mediaEngine?.updateCaptureTarget(target)
        }
        // Auto-teardown virtual display when last connected client disconnects
        if !decoded.active_sessions.isEmpty {
            hadActiveSessions = true
        } else if hadActiveSessions && virtualDisplay.isActive {
            hadActiveSessions = false
            setVirtualDisplay(enabled: false, placement: decoded.display_placement)
        }
    }

    func approvePairing(_ reqId: String) {
        core.approvePairing(reqId)
        refresh()
    }

    func rejectPairing(_ reqId: String) {
        core.rejectPairing(reqId)
        refresh()
    }

    func revokeDevice(_ devId: String) {
        core.revokeDevice(devId)
        refresh()
    }

    func setUsbOnly(_ enabled: Bool) {
        core.setBindMode(usbOnly: enabled)
        if enabled {
            bonjour.stop()
        } else if let snap = snapshot {
            bonjour.start(name: snap.host_name, port: Int(snap.port), fingerprint: snap.host_fingerprint)
        }
        refresh()
    }

    func setVirtualDisplay(enabled: Bool, placement: String, scalePreset: String? = nil) {
        let preset = scalePreset ?? snapshot?.display_scale_preset ?? "default"
        let vp = snapshot?.client_viewport
        if enabled {
            virtualDisplay.enablePreset(
                preset: preset,
                placement: placement,
                clientWidth: vp?.width,
                clientHeight: vp?.height
            )
            core.setVirtualDisplayID(virtualDisplay.displayID)
            mediaEngine?.setVirtualDisplayID(virtualDisplay.displayID)
        } else {
            hadActiveSessions = false
            virtualDisplay.destroy()
            core.setVirtualDisplayID(0)
            mediaEngine?.setVirtualDisplayID(0)
        }
        core.setVirtualDisplay(enabled: enabled && virtualDisplay.isActive, placement: placement)
        core.setDisplayScale(preset)
        refresh()
    }

    func setDisplayScale(_ preset: String) {
        core.setDisplayScale(preset)
        if virtualDisplay.isActive {
            let placement = snapshot?.display_placement ?? "right"
            let vp = snapshot?.client_viewport
            virtualDisplay.enablePreset(
                preset: preset,
                placement: placement,
                clientWidth: vp?.width,
                clientHeight: vp?.height
            )
            core.setVirtualDisplayID(virtualDisplay.displayID)
            mediaEngine?.setVirtualDisplayID(virtualDisplay.displayID)
        }
        refresh()
    }

    func setCaptureQuality(maxWidth: UInt32, maxFps: UInt32) {
        core.setCaptureQuality(maxWidth: maxWidth, maxFps: maxFps)
        mediaEngine?.syncCaptureQualityIfChanged()
        refresh()
    }

    func rotatePairingCode() {
        core.rotatePairingNonce()
        refresh()
    }

    func setKeepAwake(_ enabled: Bool) {
        core.setKeepAwake(enabled)
        syncKeepAwakeAssertion(enabled)
        refresh()
    }

    private func syncKeepAwakeAssertion(_ enabled: Bool) {
        if enabled && !hasSleepAssertion {
            var assertionID: IOPMAssertionID = 0
            let reason = "SlateLink Keep Mac Awake" as CFString
            let res = IOPMAssertionCreateWithName(
                kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
                IOPMAssertionLevel(kIOPMAssertionLevelOn),
                reason,
                &assertionID
            )
            if res == kIOReturnSuccess {
                sleepAssertionID = assertionID
                hasSleepAssertion = true
            }
        } else if !enabled && hasSleepAssertion {
            releaseSleepAssertion()
        }
        if keepAwakeActive != hasSleepAssertion {
            keepAwakeActive = hasSleepAssertion
        }
    }

    private func releaseSleepAssertion() {
        if hasSleepAssertion {
            IOPMAssertionRelease(sleepAssertionID)
            hasSleepAssertion = false
            sleepAssertionID = 0
            keepAwakeActive = false
        }
    }

    private func syncAudioTapState(_ snap: HostSnapshotModel) {
        guard let tap = audioTapEngine else { return }
        let wantActive = snap.audio_stream_enabled && !snap.active_sessions.isEmpty && !snap.paused
        if wantActive && !tap.isRunning {
            let ok = tap.start(muteLocal: snap.mute_local_speakers)
            audioTapActiveFlag.withLock { $0 = ok }
            if audioTapActive != ok { audioTapActive = ok }
        } else if !wantActive && tap.isRunning {
            tap.stop()
            audioTapActiveFlag.withLock { $0 = false }
            if audioTapActive { audioTapActive = false }
        } else if wantActive && tap.isRunning && tap.isMutedLocal != snap.mute_local_speakers {
            tap.updateMuteLocal(snap.mute_local_speakers)
        }
    }

    private func drainPendingClipboardImage(enabled: Bool) {
        guard enabled, let dataUrl = core.popPendingClipboardImage() else { return }
        guard let comma = dataUrl.firstIndex(of: ",") else { return }
        let b64 = String(dataUrl[dataUrl.index(after: comma)...])
        guard let imgData = Data(base64Encoded: b64), let image = NSImage(data: imgData) else { return }
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([image])
    }

    func setUpdateCheckOptIn(_ enabled: Bool) {
        core.setUpdateCheckOptIn(enabled)
        refresh()
    }

    func activateLicense(_ key: String) {
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            licenseFeedback = "Paste an SL1 license key first."
            return
        }
        if core.activateLicense(trimmed) {
            licenseFeedback = "License verified offline."
            refresh()
        } else {
            licenseFeedback = "Invalid or tampered Ed25519 license key."
        }
    }

    func clearLicense() {
        core.clearLicense()
        licenseFeedback = "Reverted to trial mode."
        refresh()
    }

    private func syncVirtualDisplayFromSnapshot(_ snap: HostSnapshotModel) {
        guard snap.virtual_display_probe.supported else { return }
        let vp = snap.client_viewport
        if snap.virtual_display_enabled && !virtualDisplay.isActive {
            virtualDisplay.enablePreset(
                preset: snap.display_scale_preset,
                placement: snap.display_placement,
                clientWidth: vp?.width,
                clientHeight: vp?.height
            )
            core.setVirtualDisplayID(virtualDisplay.displayID)
            mediaEngine?.setVirtualDisplayID(virtualDisplay.displayID)
        } else if !snap.virtual_display_enabled && virtualDisplay.isActive {
            virtualDisplay.destroy()
            core.setVirtualDisplayID(0)
            mediaEngine?.setVirtualDisplayID(0)
        } else if virtualDisplay.isActive {
            if virtualDisplay.activeScalePreset != snap.display_scale_preset {
                virtualDisplay.enablePreset(
                    preset: snap.display_scale_preset,
                    placement: snap.display_placement,
                    clientWidth: vp?.width,
                    clientHeight: vp?.height
                )
                core.setVirtualDisplayID(virtualDisplay.displayID)
                mediaEngine?.setVirtualDisplayID(virtualDisplay.displayID)
            } else if virtualDisplay.activePlacement != snap.display_placement {
                virtualDisplay.applyPlacement(snap.display_placement)
            }
        }
    }

    private func syncRunningApps(force: Bool) {
        let now = Date()
        if !force && now.timeIntervalSince(lastRunningAppsPush) < 2.5 {
            return
        }
        lastRunningAppsPush = now
        let selfBundle = Bundle.main.bundleIdentifier
        let apps = NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular && !$0.isTerminated && $0.bundleIdentifier != nil && $0.bundleIdentifier != selfBundle }
            .prefix(24)
            .map { app in
                RunningAppPayload(
                    bundle_id: app.bundleIdentifier ?? "",
                    name: app.localizedName ?? (app.bundleIdentifier ?? "App"),
                    pid: app.processIdentifier,
                    is_active: app.isActive
                )
            }
        if apps != lastRunningApps {
            lastRunningApps = apps
            let coreRef = self.core
            bgQueue.async {
                coreRef.setRunningApps(apps)
            }
        }
    }

    func activateApp(bundleId: String) {
        if let app = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == bundleId }) {
            app.activate(options: [])
        }
    }

    func quitApp(bundleId: String) {
        if let app = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == bundleId }) {
            app.terminate()
        }
    }

    func setStaticSharpen(_ enabled: Bool) {
        sharpenFlag.withLock { $0 = enabled }
        core.setStaticSharpen(enabled)
        refresh()
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        launchAtLoginError = nil
        if #available(macOS 13.0, *) {
            do {
                if enabled {
                    try SMAppService.mainApp.register()
                } else {
                    try SMAppService.mainApp.unregister()
                }
                launchAtLogin = SMAppService.mainApp.status == .enabled
            } catch {
                launchAtLogin = SMAppService.mainApp.status == .enabled
                launchAtLoginError = "Move SlateLink.app to /Applications to enable Launch at Login (\(error.localizedDescription))."
            }
        }
    }

    func setClipboardSync(_ enabled: Bool) {
        core.setClipboardSync(enabled)
        refresh()
    }

    func setAudioStream(_ enabled: Bool) {
        core.setAudioStream(enabled)
        refresh()
    }

    func setMuteLocalSpeakers(_ enabled: Bool) {
        core.setMuteLocalSpeakers(enabled)
        refresh()
    }

    func setPaused(_ paused: Bool) {
        pausedFlag.withLock { $0 = paused }
        isPaused = paused
        core.setPaused(paused)
        refresh()
    }

    func relaunchApp() {
        let bundlePath = Bundle.main.bundlePath
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        if bundlePath.hasSuffix(".app") {
            process.arguments = ["-c", "sleep 0.6; open -n \"$1\"", "--", bundlePath]
        } else if let execPath = Bundle.main.executableURL?.path, !execPath.isEmpty {
            process.arguments = ["-c", "sleep 0.6; exec \"$1\"", "--", execPath]
        } else {
            statusLine = "Relaunch failed: executable path unavailable"
            return
        }
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
            NSApplication.shared.terminate(nil)
        } catch {
            statusLine = "Relaunch failed: \(error.localizedDescription)"
        }
    }

    func copyUrl() {
        guard let url = snapshot?.server_url else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url, forType: .string)
    }

    func copyDiagnostics() {
        var lines: [String] = [
            "SlateLink Diagnostics (local-only)",
            "Status: \(statusSummary)"
        ]
        if let snap = snapshot {
            let bindLabel = snap.bind_mode == "usb_only_loopback" ? "usb_only_loopback (127.0.0.1)" : "\(snap.bind_mode) (\(snap.bind_ip))"
            lines.append(contentsOf: [
                "Host: \(snap.host_name)",
                "Server URL: \(snap.server_url)",
                "Bind Mode: \(bindLabel)",
                "Transport Security: \(snap.transport_security)",
                "Paused: \(snap.paused ? "yes" : "no")",
                "Capture Source: \(snap.capture_source) (\(snap.metrics.capture_backend))",
                "Encoder: \(snap.metrics.hardware_encoder)",
                "Virtual Display Probe: \(snap.virtual_display_probe.supported ? "supported" : "fallback") — \(snap.virtual_display_probe.note)",
                "Screen Recording: \(screenRecordingGranted ? "granted" : "missing")",
                "Accessibility Input: \(accessibilityGranted ? "granted" : "missing")",
                "Active Sessions: \(snap.active_sessions.count)",
                String(format: "Memory (RSS): %.1f MB (SLO <=%d/%d MB)", snap.metrics.rss_mb, snap.metrics.idle_rss_slo_mb, snap.metrics.active_rss_slo_mb),
                "VPN Detected: \(snap.diagnostics.vpn_detected ? "yes" : "no")",
                "AP Isolation Hint: \(snap.diagnostics.ap_isolation_hint)"
            ])
        } else {
            lines.append(contentsOf: [
                "Snapshot: unavailable (\(statusLine))",
                "Screen Recording: \(screenRecordingGranted ? "granted" : "missing")",
                "Accessibility Input: \(accessibilityGranted ? "granted" : "missing")"
            ])
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(lines.joined(separator: "\n"), forType: .string)
    }

    private nonisolated func generateQRCode(from text: String) -> NSImage? {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue("H", forKey: "inputCorrectionLevel")
        guard let out = filter.outputImage else { return nil }
        let scaled = out.transformed(by: CGAffineTransform(scaleX: 10, y: 10))
        guard let cgImage = Self.qrContext.createCGImage(scaled, from: scaled.extent) else { return nil }
        let rep = NSBitmapImageRep(cgImage: cgImage)
        let img = NSImage(size: NSSize(width: cgImage.width, height: cgImage.height))
        img.addRepresentation(rep)
        return img
    }

    private func schedulePollTimer(interval: TimeInterval) {
        guard pollTimer == nil || abs(currentPollInterval - interval) > 0.05 else { return }
        currentPollInterval = interval
        pollTimer?.invalidate()
        pollTimer = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.refresh()
            }
        }
    }
}
