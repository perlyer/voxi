import CoreAudio
import Foundation
import ScreenCaptureKit

extension CaptureSession {
    func installDeviceObserver() -> Bool {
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

    func removeDeviceObserver() {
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

    func observeInputDeviceChange() {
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

    func observeOutputDeviceChange() {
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

    func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID) {
        rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID, completion: nil)
    }

    func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID, completion: CheckedContinuation<Void, Error>?) {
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
                    await abortCancelledReplacementStream(newStream, completion: onceCompletion)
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
                    await abortCancelledReplacementStream(newStream, completion: onceCompletion)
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

    func microphoneUnavailable() {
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

    private func abortCancelledReplacementStream(_ newStream: any CaptureStream, completion: OnceContinuation) async {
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
        completion.resume(throwing: CancellationError())
    }
}
