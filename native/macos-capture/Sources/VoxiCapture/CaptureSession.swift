import AVFoundation
import CoreAudio
import CoreMedia
import Foundation
import ScreenCaptureKit

final class CaptureSession: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    enum LifecycleState {
        case stopped
        case starting
        case running
        case stopping
        case stopFailed
    }

    let context: UnsafeMutableRawPointer?
    let eventCallback: VoxiCaptureEventCallback
    let pcmCallback: VoxiCapturePcmCallback
    let streamFactory: CaptureStreamFactory
    let listenerRegistrar: AudioPropertyListenerRegistrar
    let lifecycleTimeout: DispatchTimeInterval
    let microphoneAccessCheck: @Sendable () async -> Bool
    let resolveMicrophoneID: @Sendable (String?) -> String?
    var lastTimestamp = [UInt32: UInt64]()
    var lastFormat = [UInt32: (sampleRate: UInt32, channels: UInt32)]()
    var _generation: UInt64 = 0
    let generationLock = NSLock()
    var generation: UInt64 {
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
    var microphonePcmArmed = false
    var activeOutputStream: ObjectIdentifier?
    var terminatedOutputStreams = Set<ObjectIdentifier>()
    // One serial queue owns timestamp/format/output-stream state for both ScreenCaptureKit outputs.
    let outputStateQueue = DispatchQueue(label: "dev.voxi.capture.output-state")
    // This queue serializes synchronous FFI lifecycle calls and device observer reactions.
    let lifecycleQueue = DispatchQueue(label: "dev.voxi.capture.lifecycle")
    let deviceObserverQueue = DispatchQueue(label: "dev.voxi.capture.device-observer")
    // Protects shared lifecycle state, active stream pointer, and in-flight Tasks across
    // lifecycleQueue and Swift cooperative pool Tasks. Lock order: lifecycleQueue -> outputStateQueue -> stateLock.
    let stateLock = NSLock()
    let lifecycleTaskGroup = DispatchGroup()
    var _stream: (any CaptureStream)?
    var _activeMicrophoneID: String?
    var _preferredMicrophoneID: String?
    var _lifecycleState: LifecycleState = .stopped
    var _lifecycleGeneration: UInt64 = 0
    var _inFlightTaskIDs = Set<UUID>()
    var _activeTasks = [UUID: Task<Void, Never>]()
    var _events = [CaptureSessionEvent]()
    var inputDeviceObserverInstalled = false
    var inputDeviceObserver: AudioObjectPropertyListenerBlock?
    var outputDeviceObserver: AudioObjectPropertyListenerBlock?
    var deviceChangeState = DeviceChangeState(inputEndpoint: kAudioObjectUnknown, outputEndpoint: kAudioObjectUnknown)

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

    func invalidateLifecycleTasks() -> UInt64 {
        let (nextGeneration, tasksToCancel): (UInt64, [Task<Void, Never>]) = stateLock.withLock {
            _lifecycleGeneration &+= 1
            return (_lifecycleGeneration, Array(_activeTasks.values))
        }
        for task in tasksToCancel {
            task.cancel()
        }
        return nextGeneration
    }

    func isOperationCancelled(_ opGeneration: UInt64) -> Bool {
        Task.isCancelled || stateLock.withLock { _lifecycleGeneration != opGeneration }
    }

    func spawnLifecycleTask(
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

    func waitForInFlightLifecycleTasks(timeout: DispatchTimeInterval) -> Bool {
        if stateLock.withLock({ _inFlightTaskIDs.isEmpty }) {
            return true
        }
        _ = lifecycleTaskGroup.wait(timeout: .now() + timeout)
        return stateLock.withLock { _inFlightTaskIDs.isEmpty }
    }

    func startCaptureSynchronously() -> Int32 {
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

    func stopCaptureSynchronously() -> Int32 {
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

    func startCapture(opGeneration: UInt64, preferredMicrophoneID: String?) async -> Int32 {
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

    static func defaultResolveMicrophoneID(_ preferred: String?) -> String? {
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

    func handleStreamDidStopWithError(source: ObjectIdentifier) {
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

    func copyPcm(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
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

    func emitFormatIfChanged(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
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

    func role(_ type: SCStreamOutputType) -> UInt32 { type == .audio ? CaptureOutputType.audio.rawValue : CaptureOutputType.microphone.rawValue }
    // This is the sole ownership/arming decision for production SCStream callbacks and the
    // minimal test delivery seam. It runs on outputStateQueue in both cases.
    func acceptsPcm(from source: ObjectIdentifier, role: UInt32) -> Bool {
        guard activeOutputStream == source else { return false }
        return role != CaptureOutputType.microphone.rawValue || microphonePcmArmed
    }
    func disarmOutputStream(_ stream: any CaptureStream) {
        let source = ObjectIdentifier(stream)
        outputStateQueue.sync {
            guard activeOutputStream == source else { return }
            microphonePcmArmed = false
            activeOutputStream = nil
        }
    }
    func emit(_ kind: CaptureEventKind, role: UInt32, timestamp: UInt64, detail: UInt32 = 0, channels: UInt32 = 0) { eventCallback(context, kind.rawValue, role, timestamp, detail, channels, generation) }
    func emitIfActive(_ kind: CaptureEventKind, opGeneration: UInt64, role: UInt32, timestamp: UInt64, detail: UInt32 = 0, channels: UInt32 = 0) {
        guard !isOperationCancelled(opGeneration) else { return }
        emit(kind, role: role, timestamp: timestamp, detail: detail, channels: channels)
    }


    // Acknowledged stop is not callback quiescence until every sample handler already queued
    // by ScreenCaptureKit has run. Disarming on the same serial queue both drains those handlers
    // and prevents any later callback from crossing the zero-status ownership boundary.
    func stopAndQuiesce(_ stream: any CaptureStream) async throws {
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

}
