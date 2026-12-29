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

final class SystemCaptureStreamFactory: CaptureStreamFactory {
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

final class CoreAudioPropertyListenerRegistrar: AudioPropertyListenerRegistrar {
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

enum CaptureStreamFactoryError: Error { case noDisplay }

final class LockedBox<Value>: @unchecked Sendable {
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

final class OnceContinuation: @unchecked Sendable {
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
