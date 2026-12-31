import Foundation
import AudioToolbox
import CoreAudio
import os

/// Driverless macOS 14.2+ Core Audio Process Tap engine supporting real local speaker
/// muting (`CATapMuteBehavior.mutedWhenTapped`) and 48 kHz stereo PCM streaming.
/// Cleanly returns `false` on start when unsupported or denied so `MediaEngine` can
/// fall back to ScreenCaptureKit audio without errors.
final class AudioTapEngine {
    private let onAudio: (UInt32, UInt32, Data) -> Void
    private let shouldCapture: () -> Bool
    private let queue = DispatchQueue(label: "com.slatelink.audiotap", qos: .userInteractive)
    private let lock = OSAllocatedUnfairLock(initialState: State())

    private struct State {
        var tapID: AudioObjectID = kAudioObjectUnknown
        var aggregateDeviceID: AudioObjectID = kAudioObjectUnknown
        var ioProcID: AudioDeviceIOProcID?
        var isRunning = false
        var muteLocal = false
        var tapDescription: AnyObject?
    }

    init(
        onAudio: @escaping (UInt32, UInt32, Data) -> Void,
        shouldCapture: @escaping () -> Bool
    ) {
        self.onAudio = onAudio
        self.shouldCapture = shouldCapture
    }

    deinit {
        stop()
    }

    var isRunning: Bool {
        lock.withLock { $0.isRunning }
    }

    var isMutedLocal: Bool {
        lock.withLock { $0.muteLocal }
    }

    @discardableResult
    func start(muteLocal: Bool) -> Bool {
        if #available(macOS 14.2, *) {
            stop()
            return startProcessTap(muteLocal: muteLocal)
        }
        return false
    }

    func updateMuteLocal(_ muteLocal: Bool) {
        let needsRestart = lock.withLock { st -> Bool in
            guard st.isRunning, st.muteLocal != muteLocal else { return false }
            return true
        }
        if needsRestart {
            _ = start(muteLocal: muteLocal)
        }
    }

    func stop() {
        if #available(macOS 14.2, *) {
            let st = lock.withLock { state -> State in
                let copy = state
                state = State()
                return copy
            }
            if st.aggregateDeviceID != kAudioObjectUnknown {
                if let proc = st.ioProcID {
                    AudioDeviceStop(st.aggregateDeviceID, proc)
                    AudioDeviceDestroyIOProcID(st.aggregateDeviceID, proc)
                }
                AudioHardwareDestroyAggregateDevice(st.aggregateDeviceID)
            }
            if st.tapID != kAudioObjectUnknown {
                AudioHardwareDestroyProcessTap(st.tapID)
            }
        }
    }

    @available(macOS 14.2, *)
    private func startProcessTap(muteLocal: Bool) -> Bool {
        let tapDesc = CATapDescription(stereoGlobalTapButExcludeProcesses: [])
        tapDesc.name = "SlateLink System Audio Tap"
        tapDesc.isPrivate = true
        tapDesc.muteBehavior = muteLocal ? .mutedWhenTapped : .unmuted

        var tapID: AudioObjectID = kAudioObjectUnknown
        let tapStatus = AudioHardwareCreateProcessTap(tapDesc, &tapID)
        guard tapStatus == noErr, tapID != kAudioObjectUnknown else {
            return false
        }

        let aggUID = "com.slatelink.audiotap.\(UUID().uuidString)"
        let tapEntry: [String: Any] = [
            kAudioSubTapUIDKey: tapDesc.uuid.uuidString,
            kAudioSubTapDriftCompensationKey: true,
        ]
        let aggDesc: [String: Any] = [
            kAudioAggregateDeviceNameKey: "SlateLink Audio Tap Aggregate",
            kAudioAggregateDeviceUIDKey: aggUID,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [tapEntry],
        ]

        var aggID: AudioObjectID = kAudioObjectUnknown
        let aggStatus = AudioHardwareCreateAggregateDevice(aggDesc as CFDictionary, &aggID)
        guard aggStatus == noErr, aggID != kAudioObjectUnknown else {
            AudioHardwareDestroyProcessTap(tapID)
            return false
        }

        let sampleRate = readSampleRate(deviceID: aggID)
        let outRate = UInt32(max(16000, min(48000, Int(sampleRate.rounded()))))
        let outChannels: UInt32 = 2

        var procID: AudioDeviceIOProcID?
        let ioStatus = AudioDeviceCreateIOProcIDWithBlock(&procID, aggID, queue) { [weak self] _, inInputData, _, _, _ in
            guard let self = self, self.shouldCapture() else { return }
            let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: inInputData))
            guard let first = buffers.first, let rawData = first.mData, first.mDataByteSize >= 8 else { return }

            let channels = Int(first.mNumberChannels)
            if buffers.count >= 2,
               let leftPtr = buffers[0].mData?.assumingMemoryBound(to: Float.self),
               let rightPtr = buffers[1].mData?.assumingMemoryBound(to: Float.self) {
                let frames = Int(buffers[0].mDataByteSize) / MemoryLayout<Float>.size
                guard frames > 0 else { return }
                var pcm = Data(capacity: frames * 4)
                for i in 0..<frames {
                    let l = max(-1.0, min(1.0, leftPtr[i]))
                    let r = max(-1.0, min(1.0, rightPtr[i]))
                    var lv = Int16((l * 32767.0).rounded()).littleEndian
                    var rv = Int16((r * 32767.0).rounded()).littleEndian
                    withUnsafeBytes(of: &lv) { pcm.append(contentsOf: $0) }
                    withUnsafeBytes(of: &rv) { pcm.append(contentsOf: $0) }
                }
                self.onAudio(outRate, outChannels, pcm)
            } else if channels >= 2 {
                let ptr = rawData.assumingMemoryBound(to: Float.self)
                let totalSamples = Int(first.mDataByteSize) / MemoryLayout<Float>.size
                let frames = totalSamples / channels
                guard frames > 0 else { return }
                var pcm = Data(capacity: frames * 4)
                for i in 0..<frames {
                    let l = max(-1.0, min(1.0, ptr[i * channels]))
                    let r = max(-1.0, min(1.0, ptr[i * channels + 1]))
                    var lv = Int16((l * 32767.0).rounded()).littleEndian
                    var rv = Int16((r * 32767.0).rounded()).littleEndian
                    withUnsafeBytes(of: &lv) { pcm.append(contentsOf: $0) }
                    withUnsafeBytes(of: &rv) { pcm.append(contentsOf: $0) }
                }
                self.onAudio(outRate, outChannels, pcm)
            }
        }

        guard ioStatus == noErr, let createdProc = procID else {
            AudioHardwareDestroyAggregateDevice(aggID)
            AudioHardwareDestroyProcessTap(tapID)
            return false
        }

        let startStatus = AudioDeviceStart(aggID, createdProc)
        guard startStatus == noErr else {
            AudioDeviceDestroyIOProcID(aggID, createdProc)
            AudioHardwareDestroyAggregateDevice(aggID)
            AudioHardwareDestroyProcessTap(tapID)
            return false
        }

        let finalTapID = tapID
        let finalAggID = aggID
        lock.withLock { st in
            st.tapID = finalTapID
            st.aggregateDeviceID = finalAggID
            st.ioProcID = createdProc
            st.isRunning = true
            st.muteLocal = muteLocal
            st.tapDescription = tapDesc
        }
        return true
    }

    private func readSampleRate(deviceID: AudioObjectID) -> Double {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyNominalSampleRate,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var rate: Float64 = 48000.0
        var size = UInt32(MemoryLayout<Float64>.size)
        let status = AudioObjectGetPropertyData(deviceID, &addr, 0, nil, &size, &rate)
        if status == noErr && rate > 8000.0 {
            return rate
        }
        return 48000.0
    }
}
