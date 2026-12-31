import Foundation
import CoreMedia
import CoreVideo
import VideoToolbox
import os

/// Hardware-accelerated real-time H.264 encoder using Apple VideoToolbox.
/// Outputs Annex-B start-code NAL units with SPS/PPS prepended on every IDR keyframe
/// so browser WebCodecs (`VideoDecoder`) can decode with zero B-frame reordering delay.
final class VideoToolboxEncoder {
    private let onEncoded: (UInt32, UInt32, Bool, Data) -> Void
    private let lock = NSLock()
    private var session: VTCompressionSession?
    private var width: Int32 = 0
    private var height: Int32 = 0
    private var fps: Int32 = 60
    private var bitrateBps: Int = 18_000_000
    private var forceKeyframe = true
    private var frameIndex: Int64 = 0

    init(onEncoded: @escaping (UInt32, UInt32, Bool, Data) -> Void) {
        self.onEncoded = onEncoded
    }

    deinit {
        stop()
    }

    func requestKeyframe() {
        lock.lock()
        forceKeyframe = true
        lock.unlock()
    }

    func stop() {
        lock.lock()
        let current = session
        session = nil
        width = 0
        height = 0
        lock.unlock()
        if let s = current {
            VTCompressionSessionCompleteFrames(s, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(s)
        }
    }

    func encode(pixelBuffer: CVPixelBuffer, width: Int, height: Int, fps: Int = 60, bitrateMbps: Int = 20) {
        let w = Int32((width / 2) * 2)
        let h = Int32((height / 2) * 2)
        guard w >= 64, h >= 64 else { return }

        let targetFps = Int32(max(15, min(120, fps)))
        let targetBitrate = max(4_000_000, min(40_000_000, bitrateMbps * 1_000_000))

        lock.lock()
        let needsReset = (session == nil || self.width != w || self.height != h)
        lock.unlock()
        if needsReset {
            recreateSession(width: w, height: h, fps: targetFps, bitrateBps: targetBitrate)
        }

        lock.lock()
        let currentSession = session
        let forceKey = forceKeyframe
        forceKeyframe = false
        frameIndex &+= 1
        let ptsVal = frameIndex
        lock.unlock()
        guard let session = currentSession else { return }

        let pts = CMTime(value: ptsVal, timescale: CMTimeScale(targetFps))
        let duration = CMTime(value: 1, timescale: CMTimeScale(targetFps))
        var props: CFDictionary?
        if forceKey {
            props = [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary
        }
        VTCompressionSessionEncodeFrame(
            session,
            imageBuffer: pixelBuffer,
            presentationTimeStamp: pts,
            duration: duration,
            frameProperties: props,
            sourceFrameRefcon: nil,
            infoFlagsOut: nil
        )
    }

    private func recreateSession(width: Int32, height: Int32, fps: Int32, bitrateBps: Int) {
        stop()
        var created: VTCompressionSession?
        let encoderSpec: [CFString: Any] = [
            kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: true,
        ]
        let status = VTCompressionSessionCreate(
            allocator: nil,
            width: width,
            height: height,
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: encoderSpec as CFDictionary,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: { refcon, _, status, _, sampleBuffer in
                guard status == noErr, let refcon = refcon, let sb = sampleBuffer else { return }
                let encoder = Unmanaged<VideoToolboxEncoder>.fromOpaque(refcon).takeUnretainedValue()
                encoder.handleEncodedSample(sb)
            },
            refcon: Unmanaged.passUnretained(self).toOpaque(),
            compressionSessionOut: &created
        )
        guard status == noErr, let session = created else { return }

        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_High_AutoLevel)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: NSNumber(value: fps))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: NSNumber(value: fps * 2))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: bitrateBps))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, value: kCFBooleanTrue)
        VTCompressionSessionPrepareToEncodeFrames(session)

        lock.lock()
        self.session = session
        self.width = width
        self.height = height
        self.fps = fps
        self.bitrateBps = bitrateBps
        self.forceKeyframe = true
        lock.unlock()
    }

    private func handleEncodedSample(_ sampleBuffer: CMSampleBuffer) {
        guard CMSampleBufferDataIsReady(sampleBuffer),
              let dataBuffer = CMSampleBufferGetDataBuffer(sampleBuffer),
              let formatDesc = CMSampleBufferGetFormatDescription(sampleBuffer)
        else { return }

        let dims = CMVideoFormatDescriptionGetDimensions(formatDesc)
        let isKeyframe: Bool = {
            guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[CFString: Any]],
                  let first = attachments.first
            else { return true }
            let notSync = (first[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false
            return !notSync
        }()

        var annexB = Data()
        let startCode: [UInt8] = [0x00, 0x00, 0x00, 0x01]

        if isKeyframe {
            var spsPtr: UnsafePointer<UInt8>?
            var spsSize: Int = 0
            var ppsPtr: UnsafePointer<UInt8>?
            var ppsSize: Int = 0
            var nalHeaderLen: Int32 = 4
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                formatDesc,
                parameterSetIndex: 0,
                parameterSetPointerOut: &spsPtr,
                parameterSetSizeOut: &spsSize,
                parameterSetCountOut: nil,
                nalUnitHeaderLengthOut: &nalHeaderLen
            ) == noErr, let sps = spsPtr {
                annexB.append(contentsOf: startCode)
                annexB.append(sps, count: spsSize)
            }
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                formatDesc,
                parameterSetIndex: 1,
                parameterSetPointerOut: &ppsPtr,
                parameterSetSizeOut: &ppsSize,
                parameterSetCountOut: nil,
                nalUnitHeaderLengthOut: nil
            ) == noErr, let pps = ppsPtr {
                annexB.append(contentsOf: startCode)
                annexB.append(pps, count: ppsSize)
            }
        }

        var totalLength: Int = 0
        var dataPointer: UnsafeMutablePointer<Int8>?
        guard CMBlockBufferGetDataPointer(
            dataBuffer,
            atOffset: 0,
            lengthAtOffsetOut: nil,
            totalLengthOut: &totalLength,
            dataPointerOut: &dataPointer
        ) == noErr, let base = dataPointer else { return }

        var offset = 0
        while offset + 4 <= totalLength {
            var naluLenBE: UInt32 = 0
            memcpy(&naluLenBE, base.advanced(by: offset), 4)
            let naluLen = Int(UInt32(bigEndian: naluLenBE))
            offset += 4
            guard naluLen > 0, offset + naluLen <= totalLength else { break }
            annexB.append(contentsOf: startCode)
            base.withMemoryRebound(to: UInt8.self, capacity: totalLength) { u8 in
                annexB.append(u8.advanced(by: offset), count: naluLen)
            }
            offset += naluLen
        }

        if !annexB.isEmpty {
            onEncoded(UInt32(max(0, dims.width)), UInt32(max(0, dims.height)), isKeyframe, annexB)
        }
    }
}
