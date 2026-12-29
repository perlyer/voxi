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

struct AudioInputDeviceDescriptor: Equatable {
    let uid: String
    let name: String
    let id: AudioDeviceID
}

final class MicOnlySession: @unchecked Sendable {
    private let context: UnsafeMutableRawPointer?
    private let pcmCallback: VoxiMicPcmCallback
    private let microphoneAccessCheck: @Sendable () -> Bool
    private let stateLock = NSLock()
    /// Held across both `callbackActive` inspection and `pcmCallback` invocation so
    /// `stop()` drains any in-flight tap callback before returning to FFI callers.
    private let callbackLock = NSLock()
    private var preferredMicrophoneID: String?
    private var engine: AVAudioEngine?
    private var running = false
    private var callbackActive = false

    init(
        context: UnsafeMutableRawPointer?,
        pcmCallback: @escaping VoxiMicPcmCallback,
        microphoneAccessCheck: @escaping @Sendable () -> Bool = { MicOnlySession.defaultMicrophoneAccessGranted() }
    ) {
        self.context = context
        self.pcmCallback = pcmCallback
        self.microphoneAccessCheck = microphoneAccessCheck
    }

    static func awaitAuthorization(
        timeout: DispatchTimeInterval = .seconds(30),
        request: (@escaping @Sendable (Bool) -> Void) -> Void
    ) -> Bool {
        let sem = DispatchSemaphore(value: 0)
        let box = LockedBox(false)
        request { granted in
            box.set(granted)
            sem.signal()
        }
        guard sem.wait(timeout: .now() + timeout) == .success else {
            return false
        }
        return box.get()
    }

    static func defaultMicrophoneAccessGranted() -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return true
        case .notDetermined:
            return awaitAuthorization(timeout: .seconds(30)) { completion in
                AVCaptureDevice.requestAccess(for: .audio, completionHandler: completion)
            }
        case .denied, .restricted:
            return false
        @unknown default:
            return false
        }
    }

    func setPreferredMicrophoneID(_ uid: String?) {
        stateLock.withLock {
            let trimmed = uid?.trimmingCharacters(in: .whitespacesAndNewlines)
            preferredMicrophoneID = (trimmed?.isEmpty == true) ? nil : trimmed
        }
    }

    static func matchInputDeviceID(
        preferred: String,
        candidates: [AudioInputDeviceDescriptor]
    ) -> AudioDeviceID? {
        let trimmed = preferred.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if let exactUID = candidates.first(where: { $0.uid == trimmed }) {
            return exactUID.id
        }
        if let byName = candidates.first(where: {
            $0.name.caseInsensitiveCompare(trimmed) == .orderedSame
        }) {
            return byName.id
        }
        return nil
    }

    private static func copyDeviceStringProperty(
        _ deviceID: AudioDeviceID,
        selector: AudioObjectPropertySelector
    ) -> String? {
        var address = AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var value: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        let status = withUnsafeMutablePointer(to: &value) { ptr in
            AudioObjectGetPropertyData(deviceID, &address, 0, nil, &size, ptr)
        }
        guard status == noErr, let cf = value?.takeRetainedValue() else {
            return nil
        }
        return cf as String
    }

    private static func hasInputChannels(_ deviceID: AudioDeviceID) -> Bool {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyStreamConfiguration,
            mScope: kAudioDevicePropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain
        )
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(deviceID, &address, 0, nil, &size) == noErr,
              size >= UInt32(MemoryLayout<AudioBufferList>.size) else {
            return false
        }
        let raw = UnsafeMutableRawPointer.allocate(
            byteCount: Int(size),
            alignment: MemoryLayout<AudioBufferList>.alignment
        )
        defer { raw.deallocate() }
        guard AudioObjectGetPropertyData(deviceID, &address, 0, nil, &size, raw) == noErr else {
            return false
        }
        let list = UnsafeMutableAudioBufferListPointer(
            raw.bindMemory(to: AudioBufferList.self, capacity: 1)
        )
        return list.contains { $0.mNumberChannels > 0 }
    }

    private static func listInputDevices() -> [AudioInputDeviceDescriptor] {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(
            AudioObjectID(kAudioObjectSystemObject),
            &address,
            0,
            nil,
            &size
        ) == noErr, size > 0 else {
            return []
        }
        let count = Int(size) / MemoryLayout<AudioDeviceID>.size
        var ids = [AudioDeviceID](repeating: AudioDeviceID(kAudioObjectUnknown), count: count)
        guard AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject),
            &address,
            0,
            nil,
            &size,
            &ids
        ) == noErr else {
            return []
        }
        var results: [AudioInputDeviceDescriptor] = []
        results.reserveCapacity(ids.count)
        for deviceID in ids where deviceID != kAudioObjectUnknown && hasInputChannels(deviceID) {
            let uid = copyDeviceStringProperty(deviceID, selector: kAudioDevicePropertyDeviceUID) ?? ""
            let name = copyDeviceStringProperty(deviceID, selector: kAudioObjectPropertyName) ?? ""
            if !uid.isEmpty || !name.isEmpty {
                results.append(AudioInputDeviceDescriptor(uid: uid, name: name, id: deviceID))
            }
        }
        return results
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
        guard status == noErr, deviceID != kAudioObjectUnknown, hasInputChannels(deviceID) else {
            return nil
        }
        return deviceID
    }

    private static func resolvePreferredInputDeviceID(_ preferred: String) -> AudioDeviceID? {
        if let direct = translateUIDToDeviceID(preferred) {
            return direct
        }
        return matchInputDeviceID(preferred: preferred, candidates: listInputDevices())
    }

    func setCallbacksActiveForTesting(_ active: Bool) {
        callbackLock.withLock {
            callbackActive = active
        }
    }

    func deliverPcmSamples(_ samples: UnsafePointer<Float>, frameCount: UInt32, sampleRate: UInt32) {
        guard frameCount > 0 else { return }
        callbackLock.withLock {
            guard callbackActive else { return }
            pcmCallback(context, samples, frameCount, sampleRate)
        }
    }

    func start() -> Int32 {
        guard microphoneAccessCheck() else {
            return -10
        }
        let targetUID: String? = stateLock.withLock {
            if running {
                return ""
            }
            return preferredMicrophoneID
        }
        if targetUID == "" {
            return 0
        }

        let audioEngine = AVAudioEngine()
        let inputNode = audioEngine.inputNode

        if let targetUID, !targetUID.isEmpty {
            if var deviceID = Self.resolvePreferredInputDeviceID(targetUID),
               let unit = inputNode.audioUnit {
                let status = AudioUnitSetProperty(
                    unit,
                    kAudioOutputUnitProperty_CurrentDevice,
                    kAudioUnitScope_Global,
                    0,
                    &deviceID,
                    UInt32(MemoryLayout<AudioDeviceID>.size)
                )
                if status != noErr {
                    // Proceed with AVAudioEngine's default system input device if binding fails.
                }
            }
        }

        let hwFormat = inputNode.outputFormat(forBus: 0)
        guard hwFormat.sampleRate >= 8_000, hwFormat.channelCount >= 1 else {
            return -11
        }
        let sampleRate = UInt32(hwFormat.sampleRate.rounded())

        callbackLock.withLock {
            callbackActive = true
        }

        inputNode.installTap(onBus: 0, bufferSize: 1024, format: hwFormat) { [weak self] buffer, _ in
            guard let self else { return }
            let frames = Int(buffer.frameLength)
            guard frames > 0, let channelData = buffer.floatChannelData else { return }
            let channels = Int(buffer.format.channelCount)
            if channels == 1 {
                self.deliverPcmSamples(channelData[0], frameCount: UInt32(frames), sampleRate: sampleRate)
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
                        self.deliverPcmSamples(base, frameCount: UInt32(frames), sampleRate: sampleRate)
                    }
                }
            }
        }

        do {
            audioEngine.prepare()
            try audioEngine.start()
        } catch {
            callbackLock.withLock {
                callbackActive = false
            }
            inputNode.removeTap(onBus: 0)
            return -12
        }

        stateLock.withLock {
            engine = audioEngine
            running = true
        }
        return 0
    }

    func stop() -> Int32 {
        // Flip callbackActive under callbackLock first so any in-flight pcmCallback
        // completes before we tear down AVAudioEngine and return to FFI callers.
        callbackLock.withLock {
            callbackActive = false
        }

        let currentEngine: AVAudioEngine? = stateLock.withLock {
            let eng = engine
            engine = nil
            running = false
            return eng
        }

        if let currentEngine {
            currentEngine.inputNode.removeTap(onBus: 0)
            currentEngine.stop()
        }

        // Fence again after tap removal to guarantee total callback quiescence.
        callbackLock.withLock {}
        return 0
    }
}
