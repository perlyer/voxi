import AVFoundation
import CoreMedia
import CoreAudio
import Foundation
import ScreenCaptureKit

public typealias VoxiCaptureEventCallback = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32, UInt64, UInt32, UInt32, UInt64) -> Void
public typealias VoxiCapturePcmCallback = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<Float>?, UInt32, UInt64, UInt64) -> Void

protocol CaptureStream: AnyObject {
    func startCapture() async throws
    func stopCapture() async throws
}

extension SCStream: CaptureStream {}

protocol CaptureStreamFactory: AnyObject {
    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream
    func initialStream(microphoneID: String) -> (any CaptureStream)?
}

protocol AudioPropertyListenerRegistrar: AnyObject {
    func add(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus
    func remove(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus
}

protocol CaptureSessionCallbacks: AnyObject {
    var context: UnsafeMutableRawPointer? { get }
    var eventCallback: VoxiCaptureEventCallback { get }
    var pcmCallback: VoxiCapturePcmCallback { get }
}

extension CaptureStreamFactory {
    func initialStream(microphoneID: String) -> (any CaptureStream)? { nil }
}

private final class SystemCaptureStreamFactory: CaptureStreamFactory {
    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        guard let display = content.displays.first else { throw CaptureStreamFactoryError.noDisplay }
        let configuration = SCStreamConfiguration()
        let plan = CapturePlan.productionDefault()
        configuration.capturesAudio = true
        configuration.captureMicrophone = true
        configuration.excludesCurrentProcessAudio = plan.excludesCurrentProcessAudio
        configuration.sampleRate = plan.systemSampleRate
        configuration.microphoneCaptureDeviceID = microphoneID
        let stream = SCStream(
            filter: SCContentFilter(display: display, excludingWindows: []),
            configuration: configuration,
            delegate: output as? SCStreamDelegate
        )
        try stream.addStreamOutput(output, type: .audio, sampleHandlerQueue: queue)
        try stream.addStreamOutput(output, type: .microphone, sampleHandlerQueue: queue)
        return stream
    }
}

private final class CoreAudioPropertyListenerRegistrar: AudioPropertyListenerRegistrar {
    func add(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, listener)
    }

    func remove(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, listener)
    }
}

private enum CaptureStreamFactoryError: Error { case noDisplay }

private final class LockedBox<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    init(_ value: Value) {
        self.value = value
    }

    func get() -> Value {
        lock.withLock { value }
    }

    func set(_ newValue: Value) {
        lock.withLock { value = newValue }
    }
}

private final class OnceContinuation: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Void, Error>?

    init(_ continuation: CheckedContinuation<Void, Error>?) {
        self.continuation = continuation
    }

    func resume() {
        let pending = lock.withLock { () -> CheckedContinuation<Void, Error>? in
            let current = continuation
            continuation = nil
            return current
        }
        pending?.resume()
    }

    func resume(throwing error: any Error) {
        let pending = lock.withLock { () -> CheckedContinuation<Void, Error>? in
            let current = continuation
            continuation = nil
            return current
        }
        pending?.resume(throwing: error)
    }
}

enum CaptureSessionEvent: Equatable {
    case deviceChanged(role: CaptureOutputType, endpointID: AudioObjectID)
    case gap(role: CaptureOutputType, timestamp: UInt64)

    func isGap(for role: CaptureOutputType) -> Bool {
        if case let .gap(eventRole, _) = self { return eventRole == role }
        return false
    }

    var gapTimestamp: UInt64? {
        if case let .gap(_, timestamp) = self { return timestamp }
        return nil
    }
}

final class CaptureSession: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private enum LifecycleState {
        case stopped
        case starting
        case running
        case stopping
        case stopFailed
    }

    private let context: UnsafeMutableRawPointer?
    private let eventCallback: VoxiCaptureEventCallback
    private let pcmCallback: VoxiCapturePcmCallback
    private let streamFactory: CaptureStreamFactory
    private let listenerRegistrar: AudioPropertyListenerRegistrar
    private let lifecycleTimeout: DispatchTimeInterval
    private let microphoneAccessCheck: @Sendable () async -> Bool
    private let resolveMicrophoneID: @Sendable (String?) -> String?
    private var lastTimestamp = [UInt32: UInt64]()
    private var lastFormat = [UInt32: (sampleRate: UInt32, channels: UInt32)]()
    private var _generation: UInt64 = 0
    private let generationLock = NSLock()
    private var generation: UInt64 {
        get {
            generationLock.lock()
            defer { generationLock.unlock() }
            return _generation
        }
        set {
            generationLock.lock()
            defer { generationLock.unlock() }
            _generation = newValue
        }
    }
    private var microphonePcmArmed = false
    private var activeOutputStream: ObjectIdentifier?
    private var terminatedOutputStreams = Set<ObjectIdentifier>()
    // One serial queue owns timestamp/format/output-stream state for both ScreenCaptureKit outputs.
    private let outputStateQueue = DispatchQueue(label: "dev.voxi.capture.output-state")
    // This queue serializes synchronous FFI lifecycle calls and device observer reactions.
    private let lifecycleQueue = DispatchQueue(label: "dev.voxi.capture.lifecycle")
    private let deviceObserverQueue = DispatchQueue(label: "dev.voxi.capture.device-observer")
    // Protects shared lifecycle state, active stream pointer, and in-flight Tasks across
    // lifecycleQueue and Swift cooperative pool Tasks. Lock order: lifecycleQueue -> outputStateQueue -> stateLock.
    private let stateLock = NSLock()
    private let lifecycleTaskGroup = DispatchGroup()
    private var _stream: (any CaptureStream)?
    private var _activeMicrophoneID: String?
    private var _preferredMicrophoneID: String?
    private var _lifecycleState: LifecycleState = .stopped
    private var _lifecycleGeneration: UInt64 = 0
    private var _inFlightTaskIDs = Set<UUID>()
    private var _activeTasks = [UUID: Task<Void, Never>]()
    private var _events = [CaptureSessionEvent]()
    private var inputDeviceObserverInstalled = false
    private var inputDeviceObserver: AudioObjectPropertyListenerBlock?
    private var outputDeviceObserver: AudioObjectPropertyListenerBlock?
    private var deviceChangeState = DeviceChangeState(inputEndpoint: kAudioObjectUnknown, outputEndpoint: kAudioObjectUnknown)

    var events: [CaptureSessionEvent] {
        stateLock.withLock { _events }
    }

    init(
        context: UnsafeMutableRawPointer?,
        eventCallback: @escaping VoxiCaptureEventCallback,
        pcmCallback: @escaping VoxiCapturePcmCallback,
        streamFactory: CaptureStreamFactory = SystemCaptureStreamFactory(),
        listenerRegistrar: AudioPropertyListenerRegistrar = CoreAudioPropertyListenerRegistrar(),
        lifecycleTimeout: DispatchTimeInterval = .seconds(8),
        microphoneAccessCheck: @escaping @Sendable () async -> Bool = { await CaptureSession.defaultMicrophoneAccessIsGranted() },
        resolveMicrophoneID: @escaping @Sendable (String?) -> String? = { CaptureSession.defaultResolveMicrophoneID($0) }
    ) {
        self.context = context
        self.eventCallback = eventCallback
        self.pcmCallback = pcmCallback
        self.streamFactory = streamFactory
        self.listenerRegistrar = listenerRegistrar
        self.lifecycleTimeout = lifecycleTimeout
        self.microphoneAccessCheck = microphoneAccessCheck
        self.resolveMicrophoneID = resolveMicrophoneID
    }

    static func forTesting(
        factory: CaptureStreamFactory,
        initialInputID: String,
        callbacks: (any CaptureSessionCallbacks)? = nil,
        listenerRegistrar: AudioPropertyListenerRegistrar = CoreAudioPropertyListenerRegistrar(),
        lifecycleTimeout: DispatchTimeInterval = .seconds(8),
        microphoneAccessCheck: @escaping @Sendable () async -> Bool = { true },
        resolveMicrophoneID: @escaping @Sendable (String?) -> String? = { $0 ?? "test-mic" }
    ) async -> CaptureSession {
        let session = CaptureSession(
            context: callbacks?.context,
            eventCallback: callbacks?.eventCallback ?? { _, _, _, _, _, _, _ in },
            pcmCallback: callbacks?.pcmCallback ?? { _, _, _, _, _, _ in },
            streamFactory: factory,
            listenerRegistrar: listenerRegistrar,
            lifecycleTimeout: lifecycleTimeout,
            microphoneAccessCheck: microphoneAccessCheck,
            resolveMicrophoneID: resolveMicrophoneID
        )
        guard let stream = factory.initialStream(microphoneID: initialInputID) else { return session }
        session.stateLock.withLock {
            session._stream = stream
        }
        session.outputStateQueue.sync {
            session.generation = 1
            session.microphonePcmArmed = true
            session.activeOutputStream = ObjectIdentifier(stream)
            session.terminatedOutputStreams.removeAll()
        }
        do {
            try await stream.startCapture()
            session.stateLock.withLock {
                session._lifecycleState = .running
            }
        } catch {
            do {
                try await session.stopAndQuiesce(stream)
                session.stateLock.withLock {
                    session._stream = nil
                    session._lifecycleState = .stopped
                }
            } catch {
                session.stateLock.withLock {
                    session._lifecycleState = .stopFailed
                }
            }
        }
        return session
    }

    func setPreferredMicrophoneID(_ uid: String?) {
        lifecycleQueue.sync {
            let trimmed = uid?.trimmingCharacters(in: .whitespacesAndNewlines)
            stateLock.withLock {
                _preferredMicrophoneID = (trimmed?.isEmpty == false) ? trimmed : nil
            }
        }
    }

    func start() -> Int32 {
        lifecycleQueue.sync { startCaptureSynchronously() }
    }

    func stop() -> Int32 {
        lifecycleQueue.sync { stopCaptureSynchronously() }
    }

    var hasActiveStreamForTesting: Bool {
        lifecycleQueue.sync { stateLock.withLock { _stream != nil } }
    }

    var hasInFlightLifecycleTasksForTesting: Bool {
        stateLock.withLock { !_inFlightTaskIDs.isEmpty }
    }

    private func invalidateLifecycleTasks() -> UInt64 {
        let (nextGeneration, tasksToCancel): (UInt64, [Task<Void, Never>]) = stateLock.withLock {
            _lifecycleGeneration &+= 1
            return (_lifecycleGeneration, Array(_activeTasks.values))
        }
        for task in tasksToCancel {
            task.cancel()
        }
        return nextGeneration
    }

    private func isOperationCancelled(_ opGeneration: UInt64) -> Bool {
        Task.isCancelled || stateLock.withLock { _lifecycleGeneration != opGeneration }
    }

    private func spawnLifecycleTask(
        opGeneration: UInt64,
        onFinished: (@Sendable () -> Void)? = nil,
        operation: @escaping @Sendable () async -> Void
    ) {
        let taskID = UUID()
        lifecycleTaskGroup.enter()
        stateLock.withLock {
            _ = _inFlightTaskIDs.insert(taskID)
        }
        let task = Task.detached(priority: .userInitiated) { [self] in
            defer {
                stateLock.withLock {
                    _inFlightTaskIDs.remove(taskID)
                    _activeTasks.removeValue(forKey: taskID)
                }
                lifecycleTaskGroup.leave()
                onFinished?()
            }
            await operation()
        }
        let shouldCancelImmediately: Bool = stateLock.withLock {
            if _inFlightTaskIDs.contains(taskID) {
                _activeTasks[taskID] = task
                return _lifecycleGeneration != opGeneration
            }
            return false
        }
        if shouldCancelImmediately {
            task.cancel()
        }
    }

    private func waitForInFlightLifecycleTasks(timeout: DispatchTimeInterval) -> Bool {
        if stateLock.withLock({ _inFlightTaskIDs.isEmpty }) {
            return true
        }
        _ = lifecycleTaskGroup.wait(timeout: .now() + timeout)
        return stateLock.withLock { _inFlightTaskIDs.isEmpty }
    }

    private func startCaptureSynchronously() -> Int32 {
        let canStart = stateLock.withLock {
            _stream == nil && _lifecycleState == .stopped && _inFlightTaskIDs.isEmpty
        }
        guard canStart else { return -3 }
        let (opGeneration, preferredMic): (UInt64, String?) = stateLock.withLock {
            _lifecycleState = .starting
            _lifecycleGeneration &+= 1
            return (_lifecycleGeneration, _preferredMicrophoneID)
        }
        let finished = DispatchSemaphore(value: 0)
        let resultBox = LockedBox<Int32>(-2)
        spawnLifecycleTask(opGeneration: opGeneration, onFinished: {
            finished.signal()
        }) { [self] in
            let status = await startCapture(opGeneration: opGeneration, preferredMicrophoneID: preferredMic)
            resultBox.set(status)
        }
        if finished.wait(timeout: .now() + lifecycleTimeout) == .timedOut {
            _ = invalidateLifecycleTasks()
            stateLock.withLock {
                _lifecycleState = .stopFailed
            }
            return -2
        }
        let result = resultBox.get()
        guard result == 0 else {
            return result
        }
        guard installDeviceObserver() else {
            let stopResult = stopCaptureSynchronously()
            if stopResult != 0 {
                stateLock.withLock { _lifecycleState = .stopFailed }
            }
            return -13
        }
        stateLock.withLock {
            _lifecycleState = .running
        }
        return 0
    }

    private func stopCaptureSynchronously() -> Int32 {
        let stopGeneration = invalidateLifecycleTasks()
        guard waitForInFlightLifecycleTasks(timeout: lifecycleTimeout) else {
            stateLock.withLock { _lifecycleState = .stopFailed }
            return -20
        }
        let activeStream = stateLock.withLock { _stream }
        guard let stream = activeStream else {
            outputStateQueue.sync {
                microphonePcmArmed = false
                activeOutputStream = nil
            }
            removeDeviceObserver()
            stateLock.withLock { _lifecycleState = .stopped }
            return 0
        }
        stateLock.withLock { _lifecycleState = .stopping }
        let stopped = DispatchSemaphore(value: 0)
        let resultBox = LockedBox<Int32>(-20)
        spawnLifecycleTask(opGeneration: stopGeneration, onFinished: {
            stopped.signal()
        }) { [self] in
            do {
                try await stopAndQuiesce(stream)
                stateLock.withLock {
                    if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(stream) {
                        _stream = nil
                        _activeMicrophoneID = nil
                    }
                }
                resultBox.set(0)
            } catch {
                resultBox.set(-20)
            }
        }
        if stopped.wait(timeout: .now() + lifecycleTimeout) == .timedOut {
            _ = invalidateLifecycleTasks()
            resultBox.set(-20)
        }
        let result = resultBox.get()
        guard result == 0, stateLock.withLock({ _inFlightTaskIDs.isEmpty }) else {
            stateLock.withLock { _lifecycleState = .stopFailed }
            return -20
        }
        stateLock.withLock {
            _stream = nil
            _activeMicrophoneID = nil
            _lifecycleState = .stopped
        }
        removeDeviceObserver()
        return 0
    }

    private func startCapture(opGeneration: UInt64, preferredMicrophoneID: String?) async -> Int32 {
        let micGranted = await microphoneAccessCheck()
        guard !isOperationCancelled(opGeneration) else { return -2 }
        guard micGranted else {
            emitIfActive(.permissionDenied, opGeneration: opGeneration, role: 0, timestamp: 0)
            stateLock.withLock { _lifecycleState = .stopped }
            return -10
        }
        guard let microphoneID = resolveMicrophoneID(preferredMicrophoneID) else {
            guard !isOperationCancelled(opGeneration) else { return -2 }
            emitIfActive(.fatal, opGeneration: opGeneration, role: 0, timestamp: 0, detail: 1)
            stateLock.withLock { _lifecycleState = .stopped }
            return -11
        }
        let createdStream: any CaptureStream
        do {
            createdStream = try await streamFactory.make(microphoneID: microphoneID, output: self, queue: outputStateQueue)
        } catch {
            guard !isOperationCancelled(opGeneration) else { return -2 }
            let nsErr = error as NSError
            if nsErr.domain == SCStreamErrorDomain && nsErr.code == SCStreamError.userDeclined.rawValue {
                emitIfActive(.permissionDenied, opGeneration: opGeneration, role: 0, timestamp: 0)
                stateLock.withLock { _lifecycleState = .stopped }
                return -10
            }
            emitIfActive(.fatal, opGeneration: opGeneration, role: 0, timestamp: 0, detail: 2)
            stateLock.withLock { _lifecycleState = .stopped }
            return -12
        }
        guard !isOperationCancelled(opGeneration) else {
            if let scStream = createdStream as? SCStream {
                try? scStream.removeStreamOutput(self, type: .audio)
                try? scStream.removeStreamOutput(self, type: .microphone)
            }
            return -2
        }
        stateLock.withLock {
            _stream = createdStream
            _activeMicrophoneID = microphoneID
        }
        outputStateQueue.sync {
            self.lastTimestamp.removeAll()
            self.lastFormat.removeAll()
            self.terminatedOutputStreams.removeAll()
            self.generation = 1
            self.microphonePcmArmed = true
            self.activeOutputStream = ObjectIdentifier(createdStream)
        }
        do {
            try await createdStream.startCapture()
        } catch {
            let cancelled = isOperationCancelled(opGeneration)
            if cancelled {
                disarmOutputStream(createdStream)
            } else {
                let nsErr = error as NSError
                if nsErr.domain == SCStreamErrorDomain && nsErr.code == SCStreamError.userDeclined.rawValue {
                    emitIfActive(.permissionDenied, opGeneration: opGeneration, role: 0, timestamp: 0)
                } else {
                    emitIfActive(.fatal, opGeneration: opGeneration, role: 0, timestamp: 0, detail: 2)
                }
            }
            do {
                try await stopAndQuiesce(createdStream)
                stateLock.withLock {
                    if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(createdStream) {
                        _stream = nil
                        _activeMicrophoneID = nil
                    }
                    if !cancelled {
                        _lifecycleState = .stopped
                    }
                }
            } catch {
                stateLock.withLock { _lifecycleState = .stopFailed }
            }
            if cancelled { return -2 }
            let nsErr = error as NSError
            return nsErr.domain == SCStreamErrorDomain && nsErr.code == SCStreamError.userDeclined.rawValue ? -10 : -12
        }
        if isOperationCancelled(opGeneration) {
            disarmOutputStream(createdStream)
            do {
                try await stopAndQuiesce(createdStream)
                stateLock.withLock {
                    if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(createdStream) {
                        _stream = nil
                        _activeMicrophoneID = nil
                    }
                }
            } catch {
                stateLock.withLock { _lifecycleState = .stopFailed }
            }
            return -2
        }
        return 0
    }

    private static func defaultMicrophoneAccessIsGranted() async -> Bool {
        if AVCaptureDevice.authorizationStatus(for: .audio) == .authorized { return true }
        return await AVCaptureDevice.requestAccess(for: .audio)
    }

    private static func defaultResolveMicrophoneID(_ preferred: String?) -> String? {
        if let preferred {
            let discovery = AVCaptureDevice.DiscoverySession(
                deviceTypes: [.microphone, .external],
                mediaType: .audio,
                position: .unspecified
            )
            if let matched = discovery.devices.first(where: {
                $0.uniqueID == preferred || $0.localizedName == preferred
            }) {
                return matched.uniqueID
            }
        }
        return AVCaptureDevice.default(for: .audio)?.uniqueID
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of outputType: SCStreamOutputType) {
        guard outputType == .audio || outputType == .microphone else { return }
        let outputRole = role(outputType)
        guard acceptsPcm(from: ObjectIdentifier(stream), role: outputRole) else { return }
        guard sampleBuffer.isValid, CMSampleBufferDataIsReady(sampleBuffer) else {
            emit(.gap, role: outputRole, timestamp: 0)
            return
        }
        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        let timestamp: UInt64
        if CMTIME_IS_NUMERIC(pts) {
            let seconds = CMTimeGetSeconds(pts)
            if seconds.isFinite && seconds >= 0 && seconds * 1_000_000_000.0 < Double(UInt64.max) {
                timestamp = UInt64(seconds * 1_000_000_000.0)
            } else {
                timestamp = lastTimestamp[outputRole] ?? 0
            }
        } else {
            timestamp = lastTimestamp[outputRole] ?? 0
        }
        if let previous = lastTimestamp[outputRole], timestamp > previous && (timestamp - previous) > 1_000_000_000 {
            emit(.gap, role: outputRole, timestamp: timestamp)
        }
        lastTimestamp[outputRole] = timestamp
        emitFormatIfChanged(sampleBuffer, role: outputRole, timestamp: timestamp)
        copyPcm(sampleBuffer, role: outputRole, timestamp: timestamp)
    }

    func stream(_ stream: SCStream, didStopWithError error: any Error) {
        handleStreamDidStopWithError(source: ObjectIdentifier(stream))
    }

    func simulateStreamDidStopWithErrorForTesting(_ stream: any CaptureStream) {
        handleStreamDidStopWithError(source: ObjectIdentifier(stream))
    }

    private func handleStreamDidStopWithError(source: ObjectIdentifier) {
        outputStateQueue.sync {
            terminatedOutputStreams.insert(source)
            guard activeOutputStream == source else { return }
            microphonePcmArmed = false
            activeOutputStream = nil
            // Emit inside outputStateQueue.sync so stopAndQuiesce cannot return
            // and let Rust destroy CallbackState while this callback is executing.
            emit(.fatal, role: 0, timestamp: 0, detail: 9)
        }
    }

    private func copyPcm(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer), let format = CMAudioFormatDescriptionGetStreamBasicDescription(description) else { emit(.fatal, role: role, timestamp: timestamp, detail: 3); return }
        guard AudioBufferListPcmExtractor.supports(format.pointee) else { emit(.fatal, role: role, timestamp: timestamp, detail: 4); return }
        guard let native = AudioBufferListPcmExtractor.copySamples(from: sampleBuffer, format: format.pointee) else { emit(.fatal, role: role, timestamp: timestamp, detail: 7); return }
        guard !native.isEmpty else { return }
        let channels = Int(format.pointee.mChannelsPerFrame)
        let canonicalChannels = role == CaptureOutputType.audio.rawValue ? 2 : 1
        let converted = PcmConverter.convertInterleaved(native, inputChannels: channels, outputChannels: canonicalChannels)
        let resampled = PcmConverter.resample(converted, channels: canonicalChannels, inputRate: format.pointee.mSampleRate, outputRate: 48_000)
        guard !resampled.isEmpty, let sampleCount = UInt32(exactly: resampled.count) else { return }
        resampled.withUnsafeBufferPointer { pcmCallback(context, role, $0.baseAddress, sampleCount, timestamp, generation) }
    }

    private func emitFormatIfChanged(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer),
              let format = CMAudioFormatDescriptionGetStreamBasicDescription(description) else { return }
        let sampleRate = format.pointee.mSampleRate
        guard sampleRate.isFinite, sampleRate >= 1_000, sampleRate <= 768_000,
              let roundedRate = UInt32(exactly: sampleRate.rounded()) else { return }
        let value = (roundedRate, format.pointee.mChannelsPerFrame)
        guard lastFormat[role]?.sampleRate != value.0 || lastFormat[role]?.channels != value.1 else { return }
        lastFormat[role] = value
        emit(.formatChanged, role: role, timestamp: timestamp, detail: value.0, channels: value.1)
    }

    private func role(_ type: SCStreamOutputType) -> UInt32 { type == .audio ? CaptureOutputType.audio.rawValue : CaptureOutputType.microphone.rawValue }
    // This is the sole ownership/arming decision for production SCStream callbacks and the
    // minimal test delivery seam. It runs on outputStateQueue in both cases.
    private func acceptsPcm(from source: ObjectIdentifier, role: UInt32) -> Bool {
        guard activeOutputStream == source else { return false }
        return role != CaptureOutputType.microphone.rawValue || microphonePcmArmed
    }
    private func disarmOutputStream(_ stream: any CaptureStream) {
        let source = ObjectIdentifier(stream)
        outputStateQueue.sync {
            guard activeOutputStream == source else { return }
            microphonePcmArmed = false
            activeOutputStream = nil
        }
    }
    private func emit(_ kind: CaptureEventKind, role: UInt32, timestamp: UInt64, detail: UInt32 = 0, channels: UInt32 = 0) { eventCallback(context, kind.rawValue, role, timestamp, detail, channels, generation) }
    private func emitIfActive(_ kind: CaptureEventKind, opGeneration: UInt64, role: UInt32, timestamp: UInt64, detail: UInt32 = 0, channels: UInt32 = 0) {
        guard !isOperationCancelled(opGeneration) else { return }
        emit(kind, role: role, timestamp: timestamp, detail: detail, channels: channels)
    }

    private func installDeviceObserver() -> Bool {
        guard !inputDeviceObserverInstalled else { return true }
        deviceChangeState = DeviceChangeState(inputEndpoint: Self.defaultInputDeviceID(), outputEndpoint: Self.defaultOutputDeviceID())
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        let observer: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.lifecycleQueue.async { [weak self] in self?.observeInputDeviceChange() }
        }
        inputDeviceObserver = observer
        guard listenerRegistrar.add(address: &address, queue: deviceObserverQueue, listener: observer) == noErr else {
            emit(.fatal, role: 0, timestamp: 0, detail: 5)
            inputDeviceObserver = nil
            return false
        }
        var outputAddress = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        let outputObserver: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.lifecycleQueue.async { [weak self] in self?.observeOutputDeviceChange() }
        }
        outputDeviceObserver = outputObserver
        guard listenerRegistrar.add(address: &outputAddress, queue: deviceObserverQueue, listener: outputObserver) == noErr else {
            _ = listenerRegistrar.remove(address: &address, queue: deviceObserverQueue, listener: observer)
            inputDeviceObserver = nil
            outputDeviceObserver = nil
            emit(.fatal, role: 0, timestamp: 0, detail: 6)
            return false
        }
        inputDeviceObserverInstalled = true
        return true
    }

    private func removeDeviceObserver() {
        guard inputDeviceObserverInstalled else { return }
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        if let inputDeviceObserver {
            _ = listenerRegistrar.remove(address: &address, queue: deviceObserverQueue, listener: inputDeviceObserver)
        }
        var outputAddress = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        if let outputDeviceObserver {
            _ = listenerRegistrar.remove(address: &outputAddress, queue: deviceObserverQueue, listener: outputDeviceObserver)
        }
        inputDeviceObserver = nil
        outputDeviceObserver = nil
        inputDeviceObserverInstalled = false
    }

    func installDeviceObserverForTesting() -> Bool {
        installDeviceObserver()
    }

    func removeDeviceObserverForTesting() {
        removeDeviceObserver()
    }

    private func observeInputDeviceChange() {
        let (isRunning, preferredMic, activeMic): (Bool, String?, String?) = stateLock.withLock {
            (_lifecycleState == .running && _inFlightTaskIDs.isEmpty, _preferredMicrophoneID, _activeMicrophoneID)
        }
        guard isRunning else { return }
        let endpointID = Self.defaultInputDeviceID()
        emit(.deviceObserved, role: CaptureOutputType.microphone.rawValue, timestamp: 0, detail: endpointID)
        guard deviceChangeState.observe(role: .microphone, endpointID: endpointID) == .rebindMicrophone else { return }
        guard let microphoneID = resolveMicrophoneID(preferredMic) else {
            microphoneUnavailable()
            return
        }
        if preferredMic != nil, activeMic == microphoneID {
            return
        }
        rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID)
    }

    private func observeOutputDeviceChange() {
        guard stateLock.withLock({ _lifecycleState == .running && _inFlightTaskIDs.isEmpty }) else { return }
        let endpointID = Self.defaultOutputDeviceID()
        emit(.deviceObserved, role: CaptureOutputType.audio.rawValue, timestamp: 0, detail: endpointID)
        guard deviceChangeState.observe(role: .audio, endpointID: endpointID) == .boundaryOnly else { return }
        emit(.deviceChanged, role: CaptureOutputType.audio.rawValue, timestamp: 0, detail: endpointID)
        recordEvent(.deviceChanged(role: .audio, endpointID: endpointID))
    }

    private func recordEvent(_ event: CaptureSessionEvent) {
        stateLock.withLock {
            if _events.count >= 256 {
                _events.removeFirst(_events.count - 255)
            }
            _events.append(event)
        }
    }

    func rebindMicrophoneForTesting(to microphoneID: String, endpointID: AudioObjectID) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            lifecycleQueue.async { [weak self] in
                guard let self else { continuation.resume(throwing: CancellationError()); return }
                self.rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID, completion: continuation)
            }
        }
    }

    func microphoneUnavailableForTesting() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            lifecycleQueue.async { [weak self] in
                self?.microphoneUnavailable()
                continuation.resume()
            }
        }
    }

    private func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID) {
        rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID, completion: nil)
    }

    private func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID, completion: CheckedContinuation<Void, Error>?) {
        let onceCompletion = OnceContinuation(completion)
        let setup: (oldStream: any CaptureStream, opGeneration: UInt64)? = stateLock.withLock {
            guard _lifecycleState == .running, _inFlightTaskIDs.isEmpty, let oldStream = _stream else {
                return nil
            }
            _lifecycleGeneration &+= 1
            return (oldStream, _lifecycleGeneration)
        }
        guard let setup else {
            onceCompletion.resume()
            return
        }
        let oldStream = setup.oldStream
        let opGeneration = setup.opGeneration
        let finished = DispatchSemaphore(value: 0)
        spawnLifecycleTask(opGeneration: opGeneration, onFinished: {
            finished.signal()
        }) { [self] in
            var replacement: (any CaptureStream)?
            do {
                try await stopAndQuiesce(oldStream)
            } catch {
                stateLock.withLock { _lifecycleState = .stopFailed }
                emitIfActive(.fatal, opGeneration: opGeneration, role: 0, timestamp: 0, detail: 9)
                onceCompletion.resume(throwing: error)
                return
            }
            stateLock.withLock {
                if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(oldStream) {
                    _stream = nil
                }
            }
            guard !isOperationCancelled(opGeneration) else {
                onceCompletion.resume(throwing: CancellationError())
                return
            }
            do {
                let newStream = try await streamFactory.make(microphoneID: microphoneID, output: self, queue: outputStateQueue)
                guard !isOperationCancelled(opGeneration) else {
                    if let scStream = newStream as? SCStream {
                        try? scStream.removeStreamOutput(self, type: .audio)
                        try? scStream.removeStreamOutput(self, type: .microphone)
                    }
                    onceCompletion.resume(throwing: CancellationError())
                    return
                }
                replacement = newStream
                stateLock.withLock { _stream = newStream }
                outputStateQueue.sync {
                    self.microphonePcmArmed = false
                    self.activeOutputStream = ObjectIdentifier(newStream)
                }
                try await newStream.startCapture()
                if isOperationCancelled(opGeneration) {
                    disarmOutputStream(newStream)
                    do {
                        try await stopAndQuiesce(newStream)
                        stateLock.withLock {
                            if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(newStream) {
                                _stream = nil
                            }
                        }
                    } catch {
                        stateLock.withLock { _lifecycleState = .stopFailed }
                    }
                    onceCompletion.resume(throwing: CancellationError())
                    return
                }
                let timestamp = DispatchTime.now().uptimeNanoseconds
                let committed: Bool = outputStateQueue.sync {
                    guard !isOperationCancelled(opGeneration) else { return false }
                    self.generation += 1
                    emit(.deviceChanged, role: CaptureOutputType.microphone.rawValue, timestamp: 0, detail: endpointID)
                    emit(.gap, role: CaptureOutputType.microphone.rawValue, timestamp: timestamp, detail: endpointID)
                    self.microphonePcmArmed = true
                    return true
                }
                guard committed else {
                    disarmOutputStream(newStream)
                    do {
                        try await stopAndQuiesce(newStream)
                        stateLock.withLock {
                            if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(newStream) {
                                _stream = nil
                            }
                        }
                    } catch {
                        stateLock.withLock { _lifecycleState = .stopFailed }
                    }
                    onceCompletion.resume(throwing: CancellationError())
                    return
                }
                stateLock.withLock { _activeMicrophoneID = microphoneID }
                recordEvent(.deviceChanged(role: .microphone, endpointID: endpointID))
                recordEvent(.gap(role: .microphone, timestamp: timestamp))
                onceCompletion.resume()
            } catch {
                let cancelled = isOperationCancelled(opGeneration)
                if let replacement {
                    if cancelled {
                        disarmOutputStream(replacement)
                    }
                    do {
                        try await stopAndQuiesce(replacement)
                        stateLock.withLock {
                            if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(replacement) {
                                _stream = nil
                            }
                            if !cancelled {
                                _lifecycleState = .stopped
                            }
                        }
                    } catch {
                        stateLock.withLock { _lifecycleState = .stopFailed }
                    }
                } else if !cancelled {
                    stateLock.withLock { _lifecycleState = .stopped }
                }
                emitIfActive(.fatal, opGeneration: opGeneration, role: 0, timestamp: 0, detail: 9)
                onceCompletion.resume(throwing: cancelled ? CancellationError() : error)
            }
        }
        if finished.wait(timeout: .now() + lifecycleTimeout) == .timedOut {
            _ = invalidateLifecycleTasks()
            stateLock.withLock { _lifecycleState = .stopFailed }
            onceCompletion.resume(throwing: CancellationError())
        }
    }

    // The test stream fixture reaches the same ownership and arming decision as the native
    // output callback without having to manufacture a ScreenCaptureKit CMSampleBuffer.
    func emitMicrophonePcmForTesting(from source: any CaptureStream, sample: Float) {
        outputStateQueue.sync {
            guard acceptsPcm(from: ObjectIdentifier(source), role: CaptureOutputType.microphone.rawValue) else { return }
            var sample = sample
            withUnsafePointer(to: &sample) { pcmCallback(context, CaptureOutputType.microphone.rawValue, $0, 1, 1, generation) }
        }
    }

    private func microphoneUnavailable() {
        let setup: (oldStream: any CaptureStream, opGeneration: UInt64)? = stateLock.withLock {
            guard let oldStream = _stream else {
                _lifecycleState = .stopped
                return nil
            }
            _lifecycleGeneration &+= 1
            return (oldStream, _lifecycleGeneration)
        }
        guard let setup else {
            emit(.fatal, role: 0, timestamp: 0, detail: 8)
            return
        }
        let oldStream = setup.oldStream
        let opGeneration = setup.opGeneration
        let finished = DispatchSemaphore(value: 0)
        let stoppedBox = LockedBox<Bool>(false)
        spawnLifecycleTask(opGeneration: opGeneration, onFinished: {
            finished.signal()
        }) { [self] in
            do {
                try await stopAndQuiesce(oldStream)
                stateLock.withLock {
                    if let current = _stream, ObjectIdentifier(current) == ObjectIdentifier(oldStream) {
                        _stream = nil
                        _activeMicrophoneID = nil
                    }
                }
                stoppedBox.set(true)
            } catch {
                stoppedBox.set(false)
            }
        }
        if finished.wait(timeout: .now() + lifecycleTimeout) == .timedOut {
            _ = invalidateLifecycleTasks()
            stoppedBox.set(false)
        }
        guard stoppedBox.get(), stateLock.withLock({ _inFlightTaskIDs.isEmpty }) else {
            stateLock.withLock { _lifecycleState = .stopFailed }
            emit(.fatal, role: 0, timestamp: 0, detail: 8)
            return
        }
        stateLock.withLock { _lifecycleState = .stopped }
        emit(.fatal, role: 0, timestamp: 0, detail: 8)
    }

    // Acknowledged stop is not callback quiescence until every sample handler already queued
    // by ScreenCaptureKit has run. Disarming on the same serial queue both drains those handlers
    // and prevents any later callback from crossing the zero-status ownership boundary.
    private func stopAndQuiesce(_ stream: any CaptureStream) async throws {
        if let scStream = stream as? SCStream {
            try? scStream.removeStreamOutput(self, type: .audio)
            try? scStream.removeStreamOutput(self, type: .microphone)
        }
        let source = ObjectIdentifier(stream)
        let alreadyTerminatedBeforeStop = outputStateQueue.sync {
            terminatedOutputStreams.contains(source)
        }
        if !alreadyTerminatedBeforeStop {
            do {
                try await stream.stopCapture()
            } catch {
                let terminatedByDelegate = outputStateQueue.sync {
                    terminatedOutputStreams.contains(source)
                }
                let nsErr = error as NSError
                let isAlreadyStoppedError = nsErr.domain == SCStreamErrorDomain
                    && nsErr.code == SCStreamError.attemptToStopStreamState.rawValue
                if !(terminatedByDelegate || isAlreadyStoppedError) {
                    throw error
                }
            }
        }
        outputStateQueue.sync {
            terminatedOutputStreams.remove(source)
            guard activeOutputStream == source else { return }
            microphonePcmArmed = false
            activeOutputStream = nil
        }
    }

    private static func defaultInputDeviceID() -> AudioObjectID {
        defaultDeviceID(selector: kAudioHardwarePropertyDefaultInputDevice)
    }

    private static func defaultOutputDeviceID() -> AudioObjectID {
        defaultDeviceID(selector: kAudioHardwarePropertyDefaultOutputDevice)
    }

    private static func defaultDeviceID(selector: AudioObjectPropertySelector) -> AudioObjectID {
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr else { return kAudioObjectUnknown }
        return device
    }
}

enum AudioBufferListPcmExtractor {
    static func supports(_ format: AudioStreamBasicDescription) -> Bool {
        let flags = format.mFormatFlags
        let isFloat = (flags & kAudioFormatFlagIsFloat) != 0
        let isPacked = (flags & kAudioFormatFlagIsPacked) != 0
        let isBigEndian = (flags & kAudioFormatFlagIsBigEndian) != 0
        let isSignedInteger = (flags & kAudioFormatFlagIsSignedInteger) != 0
        let isPlanar = (flags & kAudioFormatFlagIsNonInterleaved) != 0
        let channels = Int(format.mChannelsPerFrame)
        let bytesPerFrame = isPlanar ? MemoryLayout<Float>.size : channels * MemoryLayout<Float>.size

        return format.mFormatID == kAudioFormatLinearPCM
            && format.mSampleRate.isFinite
            && format.mSampleRate >= 1_000
            && format.mSampleRate <= 768_000
            && format.mBitsPerChannel == 32
            && isFloat
            && isPacked
            && !isBigEndian
            && !isSignedInteger
            && channels > 0
            && channels <= 32
            && format.mFramesPerPacket == 1
            && format.mBytesPerFrame == UInt32(bytesPerFrame)
            && format.mBytesPerPacket == UInt32(bytesPerFrame)
    }

    static func copySamples(
        from sampleBuffer: CMSampleBuffer,
        format: AudioStreamBasicDescription
    ) -> [Float]? {
        guard supports(format) else { return nil }
        let frameCount = CMSampleBufferGetNumSamples(sampleBuffer)
        if frameCount == 0 {
            return []
        }
        var requiredSize = 0
        var status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: &requiredSize,
            bufferListOut: nil,
            bufferListSize: 0,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment),
            blockBufferOut: nil
        )
        guard status == noErr, requiredSize >= MemoryLayout<AudioBufferList>.size else { return nil }

        let storage = UnsafeMutableRawPointer.allocate(
            byteCount: requiredSize,
            alignment: MemoryLayout<AudioBufferList>.alignment
        )
        defer { storage.deallocate() }
        let audioBufferList = storage.bindMemory(to: AudioBufferList.self, capacity: 1)
        var retainedBlockBuffer: CMBlockBuffer?
        status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: nil,
            bufferListOut: audioBufferList,
            bufferListSize: requiredSize,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment),
            blockBufferOut: &retainedBlockBuffer
        )
        guard status == noErr, retainedBlockBuffer != nil else { return nil }
        return withExtendedLifetime(retainedBlockBuffer) {
            copySamples(
                from: UnsafePointer(audioBufferList),
                format: format,
                frameCount: frameCount
            )
        }
    }

    static func copySamples(
        from audioBufferList: UnsafePointer<AudioBufferList>,
        format: AudioStreamBasicDescription,
        frameCount: Int
    ) -> [Float]? {
        guard supports(format), frameCount >= 0 else { return nil }
        let channels = Int(format.mChannelsPerFrame)
        let isPlanar = (format.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let expectedBufferCount = isPlanar ? channels : 1
        let buffers = UnsafeMutableAudioBufferListPointer(
            UnsafeMutablePointer(mutating: audioBufferList)
        )
        guard buffers.count == expectedBufferCount else { return nil }

        let bytesPerFrame = Int(format.mBytesPerFrame)
        let (expectedBytes, overflow) = frameCount.multipliedReportingOverflow(by: bytesPerFrame)
        guard !overflow else { return nil }
        if frameCount == 0 {
            return buffers.allSatisfy { $0.mDataByteSize == 0 } ? [] : nil
        }

        var ownedBuffers = [[Float]]()
        ownedBuffers.reserveCapacity(expectedBufferCount)
        for buffer in buffers {
            let expectedChannels = isPlanar ? 1 : channels
            guard buffer.mNumberChannels == UInt32(expectedChannels),
                  Int(buffer.mDataByteSize) == expectedBytes,
                  buffer.mDataByteSize % UInt32(MemoryLayout<Float>.size) == 0,
                  let data = buffer.mData,
                  Int(bitPattern: data) % MemoryLayout<Float>.alignment == 0 else { return nil }
            let floatCount = expectedBytes / MemoryLayout<Float>.size
            let source = data.assumingMemoryBound(to: Float.self)
            ownedBuffers.append(Array(UnsafeBufferPointer(start: source, count: floatCount)))
        }

        return isPlanar
            ? PcmConverter.convertPlanarBytes(ownedBuffers, channels: channels)
            : ownedBuffers[0]
    }
}
