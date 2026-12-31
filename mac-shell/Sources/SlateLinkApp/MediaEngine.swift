import Foundation
import AppKit
import AudioToolbox
import CoreGraphics
import CoreMedia
import CoreVideo
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers
import ApplicationServices
import os

struct RunningAppPayload: Encodable, Equatable {
    let bundle_id: String
    let name: String
    let pid: Int32
    let is_active: Bool
}

struct WindowListItem: Encodable {
    let id: String
    let window_id: UInt32
    let app_name: String
    let title: String
    let width: UInt32
    let height: UInt32
}

private struct CaptureConfigState {
    var target: String = "main"
    var maxWidth: Int = 1600
    var maxFps: Int = 60
    var virtualDisplayID: CGDirectDisplayID = 0
    var screenRecordingGranted: Bool = false
}

private struct SharpenState {
    var workItem: DispatchWorkItem?
    var generation: UInt64 = 0
    var lastCGImage: CGImage?
    var lastFrameSize: (UInt32, UInt32) = (0, 0)
    var accumulatedDirtyRect: CGRect?
}

/// Real ScreenCaptureKit `SCStream` engine with:
/// - `queueDepth = 2` for minimum capture buffering latency
/// - `SCStreamFrameInfo.dirtyRects` idle gating + cropped 4:4:4 PNG sharpen tiles (`0x07`)
/// - Display-level app scoping for single-window capture on macOS 15+
/// - Optional hardware VideoToolbox H.264 real-time encoding for WebCodecs Secure Context clients
final class MediaEngine: NSObject, SCStreamOutput, SCStreamDelegate {
    private let onFrame: (UInt32, UInt32, Data, Bool, Double) -> Void
    private let onSharpenTile: (UInt16, UInt16, UInt16, UInt16, UInt16, UInt16, Data) -> Void
    private let onH264: (UInt32, UInt32, Bool, Data) -> Void
    private let onAudio: (UInt32, UInt32, Data) -> Void
    private let onActiveApp: (String) -> Void
    private let onWindowsUpdated: ([WindowListItem]) -> Void
    private let onMetrics: (String, String, Double) -> Void
    private let shouldEncode: () -> Bool
    private let shouldEncodeH264: () -> Bool
    private let shouldCaptureAudio: () -> Bool
    private let externalAudioActive: () -> Bool
    private let shouldSharpen: () -> Bool
    private let getCaptureQuality: () -> (maxWidth: Int, maxFps: Int)

    private var stream: SCStream?
    private let configLock = OSAllocatedUnfairLock(initialState: CaptureConfigState())
    private let encoderLabel = "jpeg_hybrid_444_tiles"
    private let vtEncoder: VideoToolboxEncoder
    private var windowRefreshTimer: Timer?
    private let streamQueue = DispatchQueue(label: "com.slatelink.scstream", qos: .userInteractive)
    private let audioQueue = DispatchQueue(label: "com.slatelink.scaudio", qos: .userInteractive)
    private let sharpenQueue = DispatchQueue(label: "com.slatelink.sharpen", qos: .utility)
    private let ciContext = CIContext(options: [.useSoftwareRenderer: false])
    private let sharpenLock = OSAllocatedUnfairLock(initialState: SharpenState())
    private let stoppedLock = OSAllocatedUnfairLock(initialState: false)
    private var isEncoding = false
    private var lastMetricsReportTime: CFAbsoluteTime = 0
    private var consecutiveRestartFailures = 0
    private var pendingRestartWorkItem: DispatchWorkItem?
    private var lastH264Active = false

    init(
        onFrame: @escaping (UInt32, UInt32, Data, Bool, Double) -> Void,
        onSharpenTile: @escaping (UInt16, UInt16, UInt16, UInt16, UInt16, UInt16, Data) -> Void = { _, _, _, _, _, _, _ in },
        onH264: @escaping (UInt32, UInt32, Bool, Data) -> Void = { _, _, _, _ in },
        onAudio: @escaping (UInt32, UInt32, Data) -> Void = { _, _, _ in },
        onActiveApp: @escaping (String) -> Void,
        onWindowsUpdated: @escaping ([WindowListItem]) -> Void,
        onMetrics: @escaping (String, String, Double) -> Void,
        shouldEncode: @escaping () -> Bool = { true },
        shouldEncodeH264: @escaping () -> Bool = { false },
        shouldCaptureAudio: @escaping () -> Bool = { false },
        externalAudioActive: @escaping () -> Bool = { false },
        shouldSharpen: @escaping () -> Bool = { true },
        getCaptureQuality: @escaping () -> (maxWidth: Int, maxFps: Int) = { (1600, 60) }
    ) {
        self.onFrame = onFrame
        self.onSharpenTile = onSharpenTile
        self.onH264 = onH264
        self.onAudio = onAudio
        self.onActiveApp = onActiveApp
        self.onWindowsUpdated = onWindowsUpdated
        self.onMetrics = onMetrics
        self.shouldEncode = shouldEncode
        self.shouldEncodeH264 = shouldEncodeH264
        self.shouldCaptureAudio = shouldCaptureAudio
        self.externalAudioActive = externalAudioActive
        self.shouldSharpen = shouldSharpen
        self.getCaptureQuality = getCaptureQuality
        self.vtEncoder = VideoToolboxEncoder(onEncoded: onH264)
        super.init()

        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(handleAppActivate(_:)),
            name: NSWorkspace.didActivateApplicationNotification,
            object: nil
        )
        if let front = NSWorkspace.shared.frontmostApplication?.localizedName {
            onActiveApp(front)
        }
    }

    deinit {
        stop()
        NSWorkspace.shared.notificationCenter.removeObserver(self)
    }

    static var screenRecordingGranted: Bool { CGPreflightScreenCaptureAccess() }
    static var accessibilityGranted: Bool { AXIsProcessTrusted() }

    static func requestScreenRecording() {
        let granted = CGRequestScreenCaptureAccess()
        if !granted {
            openScreenRecordingSettings()
        }
    }

    static func requestAccessibility() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        let granted = AXIsProcessTrustedWithOptions(opts)
        if !granted {
            openAccessibilitySettings()
        }
    }

    static func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    static func openScreenRecordingSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
    }

    func setVirtualDisplayID(_ id: CGDirectDisplayID) {
        configLock.withLock { $0.virtualDisplayID = id }
    }

    func setCachedScreenRecordingGranted(_ granted: Bool) {
        let becameGranted = configLock.withLock { cfg -> Bool in
            let changed = granted && !cfg.screenRecordingGranted
            cfg.screenRecordingGranted = granted
            return changed
        }
        if becameGranted {
            Task {
                await refreshWindows()
                await restartSCStream()
            }
        }
    }

    func updateCaptureTarget(_ target: String) {
        let (changed, granted) = configLock.withLock { cfg -> (Bool, Bool) in
            guard target != cfg.target else { return (false, cfg.screenRecordingGranted) }
            cfg.target = target
            return (true, cfg.screenRecordingGranted)
        }
        if changed && granted {
            Task { await restartSCStream() }
        }
    }

    func syncCaptureQualityIfChanged() {
        let q = getCaptureQuality()
        let clampedW = max(640, min(2560, q.maxWidth))
        let clampedFps = max(15, min(60, q.maxFps))
        let (changed, granted) = configLock.withLock { cfg -> (Bool, Bool) in
            let widthDelta = abs(clampedW - cfg.maxWidth)
            guard widthDelta >= 128 || clampedFps != cfg.maxFps else {
                return (false, cfg.screenRecordingGranted)
            }
            cfg.maxWidth = clampedW
            cfg.maxFps = clampedFps
            return (true, cfg.screenRecordingGranted)
        }
        if changed && granted && stream != nil {
            Task { await restartSCStream() }
        }
    }

    func startCaptureLoop() {
        let granted = Self.screenRecordingGranted
        configLock.withLock { $0.screenRecordingGranted = granted }
        if granted {
            Task {
                await refreshWindows()
                await restartSCStream()
            }
        }
        windowRefreshTimer?.invalidate()
        windowRefreshTimer = Timer.scheduledTimer(withTimeInterval: 4.0, repeats: true) { [weak self] _ in
            guard let self = self, self.configLock.withLock({ $0.screenRecordingGranted }) else { return }
            Task {
                await self.refreshWindows()
                if self.stream == nil {
                    await self.restartSCStream()
                }
            }
        }
    }

    func cancelPendingSharpen() {
        let workItem = sharpenLock.withLock { st -> DispatchWorkItem? in
            let item = st.workItem
            st.workItem = nil
            st.generation &+= 1
            st.lastCGImage = nil
            st.accumulatedDirtyRect = nil
            return item
        }
        workItem?.cancel()
    }

    func requestKeyframe() {
        vtEncoder.requestKeyframe()
    }

    func stop() {
        let alreadyStopped = stoppedLock.withLock { stopped -> Bool in
            if stopped { return true }
            stopped = true
            return false
        }
        windowRefreshTimer?.invalidate()
        windowRefreshTimer = nil
        pendingRestartWorkItem?.cancel()
        pendingRestartWorkItem = nil
        cancelPendingSharpen()
        vtEncoder.stop()
        guard !alreadyStopped else { return }
        if let s = stream {
            stream = nil
            Task.detached(priority: .utility) {
                try? await s.stopCapture()
            }
        }
    }

    private func refreshWindows() async {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let items: [WindowListItem] = content.windows.compactMap { win in
                guard win.isOnScreen,
                      let title = win.title, !title.isEmpty,
                      win.frame.width >= 200, win.frame.height >= 140
                else { return nil }
                let appName = win.owningApplication?.applicationName ?? "App"
                return WindowListItem(
                    id: "window:\(win.windowID)",
                    window_id: win.windowID,
                    app_name: appName,
                    title: String(title.prefix(64)),
                    width: UInt32(win.frame.width),
                    height: UInt32(win.frame.height)
                )
            }.prefix(20).map { $0 }
            onWindowsUpdated(items)
        } catch {
            // Permission not granted yet
        }
    }

    private func restartSCStream() async {
        guard !stoppedLock.withLock({ $0 }) else { return }
        if let old = stream {
            stream = nil
            try? await old.stopCapture()
        }
        guard !stoppedLock.withLock({ $0 }) else { return }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            let filter: SCContentFilter
            let q = getCaptureQuality()
            let maxW = max(640, min(2560, q.maxWidth))
            let maxFps = max(15, min(60, q.maxFps))
            let snapshot = configLock.withLock { cfg -> CaptureConfigState in
                cfg.maxWidth = maxW
                cfg.maxFps = maxFps
                return cfg
            }
            var srcW = maxW
            var srcH = max(1, maxW * 9 / 16)

            if snapshot.target.hasPrefix("window:"),
               let wid = UInt32(snapshot.target.replacingOccurrences(of: "window:", with: "")),
               let win = content.windows.first(where: { $0.windowID == wid }) {
                // Prefer display-level app scoping to avoid macOS window-level capture compositor bugs.
                if let owningApp = win.owningApplication,
                   let hostDisp = content.displays.first(where: { $0.frame.intersects(win.frame) }) ?? content.displays.first {
                    let excluded = content.windows.filter {
                        $0.owningApplication?.processID == owningApp.processID && $0.windowID != win.windowID
                    }
                    filter = SCContentFilter(display: hostDisp, including: [owningApp], exceptingWindows: excluded)
                    srcW = min(hostDisp.width, maxW)
                    srcH = max(1, Int(Double(hostDisp.height) * Double(srcW) / Double(max(hostDisp.width, 1))))
                } else {
                    filter = SCContentFilter(desktopIndependentWindow: win)
                    srcW = min(Int(win.frame.width), maxW)
                    srcH = max(1, Int(Double(win.frame.height) * Double(srcW) / max(Double(win.frame.width), 1.0)))
                }
            } else if snapshot.target == "virtual",
                      snapshot.virtualDisplayID != 0,
                      let disp = content.displays.first(where: { $0.displayID == snapshot.virtualDisplayID }) {
                filter = SCContentFilter(display: disp, excludingWindows: [])
                srcW = min(disp.width, maxW)
                srcH = max(1, Int(Double(disp.height) * Double(srcW) / Double(max(disp.width, 1))))
            } else if let disp = content.displays.first {
                filter = SCContentFilter(display: disp, excludingWindows: [])
                srcW = min(disp.width, maxW)
                srcH = max(1, Int(Double(disp.height) * Double(srcW) / Double(max(disp.width, 1))))
            } else {
                return
            }

            let cfg = SCStreamConfiguration()
            cfg.width = srcW
            cfg.height = srcH
            cfg.showsCursor = true
            cfg.queueDepth = 2
            cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange // YCbCr_420f
            cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(maxFps))
            cfg.capturesAudio = true
            cfg.excludesCurrentProcessAudio = true
            cfg.sampleRate = 48000
            cfg.channelCount = 2

            let sc = SCStream(filter: filter, configuration: cfg, delegate: self)
            try sc.addStreamOutput(self, type: .screen, sampleHandlerQueue: streamQueue)
            try sc.addStreamOutput(self, type: .audio, sampleHandlerQueue: audioQueue)
            try await sc.startCapture()
            self.stream = sc
            consecutiveRestartFailures = 0
            onMetrics("scstream_zero_copy", encoderLabel, 0.0)
        } catch {
            onMetrics("synthetic_workspace", "png_preview", 0.0)
        }
    }

    private func extractDirtyUnionRect(from sampleBuffer: CMSampleBuffer, frameW: CGFloat, frameH: CGFloat) -> (hasAttachment: Bool, union: CGRect?) {
        guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let first = attachments.first,
              let rawRects = first[.dirtyRects] as? [[String: Any]]
        else {
            return (false, nil)
        }
        guard !rawRects.isEmpty else {
            return (true, nil)
        }
        var unionRect = CGRect.null
        for dict in rawRects {
            var rect = CGRect.zero
            if CGRectMakeWithDictionaryRepresentation(dict as CFDictionary, &rect) {
                unionRect = unionRect.union(rect)
            }
        }
        if unionRect.isNull || unionRect.isEmpty {
            return (true, nil)
        }
        let clipped = unionRect.intersection(CGRect(x: 0, y: 0, width: frameW, height: frameH)).integral
        return (true, clipped.isEmpty ? nil : clipped)
    }

    private func scheduleStaticSharpen(image: CGImage, width: UInt32, height: UInt32, dirtyRect: CGRect?) {
        guard shouldSharpen(), !stoppedLock.withLock({ $0 }) else { return }
        let (prevItem, gen) = sharpenLock.withLock { st -> (DispatchWorkItem?, UInt64) in
            let prev = st.workItem
            st.generation &+= 1
            st.lastCGImage = image
            st.lastFrameSize = (width, height)
            if let r = dirtyRect {
                st.accumulatedDirtyRect = st.accumulatedDirtyRect?.union(r) ?? r
            } else {
                st.accumulatedDirtyRect = CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height))
            }
            return (prev, st.generation)
        }
        prevItem?.cancel()

        let item = DispatchWorkItem { [weak self] in
            guard let self = self,
                  !self.stoppedLock.withLock({ $0 }),
                  self.shouldEncode(),
                  self.shouldSharpen()
            else { return }
            let snapshot = self.sharpenLock.withLock { st -> (CGImage, UInt32, UInt32, CGRect?)? in
                guard st.generation == gen, let img = st.lastCGImage else { return nil }
                let dirty = st.accumulatedDirtyRect
                st.accumulatedDirtyRect = nil
                return (img, st.lastFrameSize.0, st.lastFrameSize.1, dirty)
            }
            guard let (cgImage, w, h, dirty) = snapshot, w > 0, h > 0 else { return }
            let fullRect = CGRect(x: 0, y: 0, width: CGFloat(w), height: CGFloat(h))
            let fullArea = fullRect.width * fullRect.height
            let targetRect = dirty?.intersection(fullRect).integral ?? fullRect
            let isPartialTile = !targetRect.isEmpty && (targetRect.width * targetRect.height) < (fullArea * 0.65)
                && w <= UInt32(UInt16.max) && h <= UInt32(UInt16.max)

            let start = CFAbsoluteTimeGetCurrent()
            let outputImage: CGImage
            if isPartialTile, let cropped = cgImage.cropping(to: targetRect) {
                outputImage = cropped
            } else {
                outputImage = cgImage
            }

            let mutable = NSMutableData()
            guard let dest = CGImageDestinationCreateWithData(mutable, UTType.png.identifier as CFString, 1, nil) else { return }
            CGImageDestinationAddImage(dest, outputImage, nil)
            let stillCurrent = self.sharpenLock.withLock { $0.generation == gen }
            if CGImageDestinationFinalize(dest), stillCurrent, !self.stoppedLock.withLock({ $0 }) {
                if isPartialTile {
                    self.onSharpenTile(
                        UInt16(max(0, Int(targetRect.origin.x))),
                        UInt16(max(0, Int(targetRect.origin.y))),
                        UInt16(max(1, Int(targetRect.size.width))),
                        UInt16(max(1, Int(targetRect.size.height))),
                        UInt16(w),
                        UInt16(h),
                        mutable as Data
                    )
                } else {
                    let elapsedMs = (CFAbsoluteTimeGetCurrent() - start) * 1000.0
                    self.onFrame(w, h, mutable as Data, true, elapsedMs)
                }
            }
        }
        sharpenLock.withLock { st in
            if st.generation == gen {
                st.workItem = item
            } else {
                item.cancel()
            }
        }
        sharpenQueue.asyncAfter(deadline: .now() + 0.15, execute: item)
    }

    private func handleAudioSampleBuffer(_ sampleBuffer: CMSampleBuffer) {
        // Skip ScreenCaptureKit fallback audio when Core Audio Process Tap is active.
        guard shouldCaptureAudio(), !externalAudioActive() else { return }
        guard let fmtDesc = CMSampleBufferGetFormatDescription(sampleBuffer),
              let asbdPtr = CMAudioFormatDescriptionGetStreamBasicDescription(fmtDesc)
        else { return }
        let asbd = asbdPtr.pointee
        let numFrames = CMSampleBufferGetNumSamples(sampleBuffer)
        guard numFrames > 1 else { return }

        let isFloat = (asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0
        let isNonInterleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let channels = max(1, Int(asbd.mChannelsPerFrame))
        let bufferCount = isNonInterleaved ? channels : 1

        let ablSize = MemoryLayout<AudioBufferList>.size + max(0, bufferCount - 1) * MemoryLayout<AudioBuffer>.size
        let ablRaw = UnsafeMutableRawPointer.allocate(byteCount: ablSize, alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { ablRaw.deallocate() }
        let ablPtr = ablRaw.assumingMemoryBound(to: AudioBufferList.self)

        var blockBuffer: CMBlockBuffer?
        let status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: nil,
            bufferListOut: ablPtr,
            bufferListSize: ablSize,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
            blockBufferOut: &blockBuffer
        )
        guard status == noErr else { return }
        let buffers = UnsafeMutableAudioBufferListPointer(ablPtr)
        guard let firstBuf = buffers.first, let firstData = firstBuf.mData else { return }

        let srcRate = asbd.mSampleRate > 1000 ? asbd.mSampleRate : 48000.0
        let step = srcRate >= 40000.0 ? 2 : 1
        let outRate = UInt32((srcRate / Double(step)).rounded())
        let outCount = numFrames / step
        guard outCount > 0 else { return }

        var pcm = Data(capacity: outCount * 2)
        let bytesPerSample = Int(asbd.mBitsPerChannel / 8)
        guard bytesPerSample == 4 || bytesPerSample == 2 else { return }

        func readSample(frame: Int, channel: Int) -> Float {
            if isNonInterleaved {
                guard channel < buffers.count, let ptr = buffers[channel].mData else { return 0 }
                if isFloat && bytesPerSample == 4 {
                    return ptr.assumingMemoryBound(to: Float.self)[frame]
                } else if bytesPerSample == 2 {
                    return Float(ptr.assumingMemoryBound(to: Int16.self)[frame]) / 32768.0
                }
            } else {
                let idx = frame * channels + channel
                if isFloat && bytesPerSample == 4 {
                    return firstData.assumingMemoryBound(to: Float.self)[idx]
                } else if bytesPerSample == 2 {
                    return Float(firstData.assumingMemoryBound(to: Int16.self)[idx]) / 32768.0
                }
            }
            return 0
        }

        for i in 0..<outCount {
            var acc: Float = 0
            var taps: Float = 0
            for s in 0..<step {
                let f = i * step + s
                if f < numFrames {
                    var mix: Float = 0
                    for c in 0..<channels {
                        mix += readSample(frame: f, channel: c)
                    }
                    acc += mix / Float(channels)
                    taps += 1
                }
            }
            let sample = max(-1.0, min(1.0, taps > 0 ? acc / taps : 0))
            var v = Int16((sample * 32767.0).rounded()).littleEndian
            withUnsafeBytes(of: &v) { pcm.append(contentsOf: $0) }
        }

        if !pcm.isEmpty {
            onAudio(outRate, 1, pcm)
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        if type == .audio {
            handleAudioSampleBuffer(sampleBuffer)
            return
        }
        guard type == .screen, !isEncoding, !stoppedLock.withLock({ $0 }) else { return }
        // Skip GPU/ImageIO encode completely when no client is connected.
        guard shouldEncode() else {
            cancelPendingSharpen()
            return
        }
        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let w = CVPixelBufferGetWidth(pixelBuffer)
        let h = CVPixelBufferGetHeight(pixelBuffer)
        let dirtyInfo = extractDirtyUnionRect(from: sampleBuffer, frameW: CGFloat(w), frameH: CGFloat(h))
        // True 0 fps idle power overhead when ScreenCaptureKit reports zero dirty rects.
        if dirtyInfo.hasAttachment && dirtyInfo.union == nil {
            return
        }

        isEncoding = true
        let start = CFAbsoluteTimeGetCurrent()
        defer { isEncoding = false }

        let useH264 = shouldEncodeH264()
        if useH264 {
            if !lastH264Active {
                lastH264Active = true
                vtEncoder.requestKeyframe()
            }
            let q = getCaptureQuality()
            vtEncoder.encode(pixelBuffer: pixelBuffer, width: w, height: h, fps: q.maxFps, bitrateMbps: 22)
            let elapsedMs = (CFAbsoluteTimeGetCurrent() - start) * 1000.0
            let now = CFAbsoluteTimeGetCurrent()
            if now - lastMetricsReportTime >= 0.5 {
                lastMetricsReportTime = now
                onMetrics("scstream_zero_copy", "videotoolbox_h264", elapsedMs)
            }
            if shouldSharpen(),
               let cgImage = ciContext.createCGImage(CIImage(cvPixelBuffer: pixelBuffer), from: CGRect(x: 0, y: 0, width: w, height: h)) {
                scheduleStaticSharpen(image: cgImage, width: UInt32(w), height: UInt32(h), dirtyRect: dirtyInfo.union)
            }
            return
        }
        lastH264Active = false

        let ciImage = CIImage(cvPixelBuffer: pixelBuffer)
        guard let cgImage = ciContext.createCGImage(ciImage, from: CGRect(x: 0, y: 0, width: w, height: h)) else { return }

        // Live motion frames always use fast JPEG to prevent 1-2.5 MB PNG spikes during scrolling.
        // A cropped lossless 4:4:4 PNG sharpen tile is debounced for 150 ms on a utility queue.
        let mutable = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(mutable, UTType.jpeg.identifier as CFString, 1, nil) else { return }
        let opts: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: 0.72]
        CGImageDestinationAddImage(dest, cgImage, opts as CFDictionary)
        if CGImageDestinationFinalize(dest) {
            let elapsedMs = (CFAbsoluteTimeGetCurrent() - start) * 1000.0
            let now = CFAbsoluteTimeGetCurrent()
            if now - lastMetricsReportTime >= 0.5 {
                lastMetricsReportTime = now
                onMetrics("scstream_zero_copy", encoderLabel, elapsedMs)
            }
            onFrame(UInt32(w), UInt32(h), mutable as Data, false, elapsedMs)
            scheduleStaticSharpen(image: cgImage, width: UInt32(w), height: UInt32(h), dirtyRect: dirtyInfo.union)
        }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        self.stream = nil
        guard !stoppedLock.withLock({ $0 }),
              configLock.withLock({ $0.screenRecordingGranted })
        else { return }
        consecutiveRestartFailures += 1
        guard consecutiveRestartFailures <= 5 else {
            onMetrics("synthetic_workspace", "png_preview", 0.0)
            return
        }
        let delay = min(8.0, 0.5 * pow(2.0, Double(consecutiveRestartFailures - 1)))
        pendingRestartWorkItem?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self = self,
                  self.stream == nil,
                  self.configLock.withLock({ $0.screenRecordingGranted })
            else { return }
            Task { await self.restartSCStream() }
        }
        pendingRestartWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    @objc private func handleAppActivate(_ notification: Notification) {
        if let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
           let name = app.localizedName {
            onActiveApp(name)
        }
    }
}
