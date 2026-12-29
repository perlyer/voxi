import AVFoundation
import AudioToolbox
import CoreAudio
import Foundation

public typealias VoxiMicPcmCallback = @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<Float>?,
    UInt32,
    UInt32
) -> Void

final class MicOnlySession: @unchecked Sendable {
    private let context: UnsafeMutableRawPointer?
    private let pcmCallback: VoxiMicPcmCallback
    private let microphoneAccessCheck: @Sendable () -> Bool
    private let lock = NSLock()
    private var preferredMicrophoneID: String?
    private var engine: AVAudioEngine?
    private var running = false
    private var callbackActive = true

    init(
        context: UnsafeMutableRawPointer?,
        pcmCallback: @escaping VoxiMicPcmCallback,
        microphoneAccessCheck: @escaping @Sendable () -> Bool = { MicOnlySession.defaultMicrophoneAccessGranted() }
    ) {
        self.context = context
        self.pcmCallback = pcmCallback
        self.microphoneAccessCheck = microphoneAccessCheck
    }

    static func defaultMicrophoneAccessGranted() -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return true
        case .notDetermined:
            let sem = DispatchSemaphore(value: 0)
            let box = BoolBox()
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                box.value = granted
                sem.signal()
            }
            _ = sem.wait(timeout: .now() + .seconds(30))
            return box.value
        case .denied, .restricted:
            return false
        @unknown default:
            return false
        }
    }

    func setPreferredMicrophoneID(_ uid: String?) {
        lock.lock()
        let trimmed = uid?.trimmingCharacters(in: .whitespacesAndNewlines)
        preferredMicrophoneID = (trimmed?.isEmpty == true) ? nil : trimmed
        lock.unlock()
    }

    private static func translateUIDToDeviceID(_ uid: String) -> AudioDeviceID? {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyTranslateUIDToDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var deviceID = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        var cfUID: CFString = uid as CFString
        let status = withUnsafeMutablePointer(to: &cfUID) { uidPtr in
            AudioObjectGetPropertyData(
                AudioObjectID(kAudioObjectSystemObject),
                &address,
                UInt32(MemoryLayout<CFString>.size),
                uidPtr,
                &size,
                &deviceID
            )
        }
        guard status == noErr, deviceID != kAudioObjectUnknown else {
            return nil
        }
        return deviceID
    }

    func start() -> Int32 {
        guard microphoneAccessCheck() else {
            return -10
        }
        lock.lock()
        if running {
            lock.unlock()
            return 0
        }
        let targetUID = preferredMicrophoneID
        callbackActive = true
        lock.unlock()

        let audioEngine = AVAudioEngine()
        let inputNode = audioEngine.inputNode

        if let targetUID, !targetUID.isEmpty {
            guard var deviceID = Self.translateUIDToDeviceID(targetUID) else {
                return -11
            }
            if let unit = inputNode.audioUnit {
                _ = AudioUnitSetProperty(
                    unit,
                    kAudioOutputUnitProperty_CurrentDevice,
                    kAudioUnitScope_Global,
                    0,
                    &deviceID,
                    UInt32(MemoryLayout<AudioDeviceID>.size)
                )
            }
        }

        let hwFormat = inputNode.outputFormat(forBus: 0)
        guard hwFormat.sampleRate >= 8_000, hwFormat.channelCount >= 1 else {
            return -11
        }
        let sampleRate = UInt32(hwFormat.sampleRate.rounded())

        inputNode.installTap(onBus: 0, bufferSize: 1024, format: hwFormat) { [weak self] buffer, _ in
            guard let self else { return }
            self.lock.lock()
            let active = self.callbackActive
            self.lock.unlock()
            guard active else { return }

            let frames = Int(buffer.frameLength)
            guard frames > 0, let channelData = buffer.floatChannelData else { return }
            let channels = Int(buffer.format.channelCount)
            if channels == 1 {
                self.pcmCallback(self.context, channelData[0], UInt32(frames), sampleRate)
            } else {
                var mono = [Float](repeating: 0, count: frames)
                let inv = 1.0 / Float(channels)
                for ch in 0..<channels {
                    let src = channelData[ch]
                    for i in 0..<frames {
                        mono[i] += src[i] * inv
                    }
                }
                mono.withUnsafeBufferPointer { ptr in
                    if let base = ptr.baseAddress {
                        self.pcmCallback(self.context, base, UInt32(frames), sampleRate)
                    }
                }
            }
        }

        do {
            audioEngine.prepare()
            try audioEngine.start()
        } catch {
            inputNode.removeTap(onBus: 0)
            return -12
        }

        lock.lock()
        engine = audioEngine
        running = true
        lock.unlock()
        return 0
    }

    func stop() -> Int32 {
        lock.lock()
        callbackActive = false
        let currentEngine = engine
        engine = nil
        running = false
        lock.unlock()

        if let currentEngine {
            currentEngine.inputNode.removeTap(onBus: 0)
            currentEngine.stop()
        }
        return 0
    }
}

private final class BoolBox: @unchecked Sendable {
    var value = false
}
