import CoreAudio
import Foundation

public enum CaptureOutputType: UInt32, CaseIterable, Sendable {
    case audio = 1
    case microphone = 2
}

public struct CapturePlan: Equatable, Sendable {
    public let outputTypes: [CaptureOutputType]
    public let systemSampleRate: Int
    public let excludesCurrentProcessAudio: Bool

    public static func productionDefault() -> Self {
        Self(outputTypes: [.audio, .microphone], systemSampleRate: 48_000, excludesCurrentProcessAudio: true)
    }
}

enum CaptureEventKind: UInt32 {
    case permissionDenied = 1, deviceChanged, formatChanged, gap, fatal, deviceObserved
}

enum DeviceChangeAction: Equatable {
    case none
    case boundaryOnly
    case rebindMicrophone
}

struct DeviceChangeState {
    private var inputEndpoint: AudioObjectID
    private var outputEndpoint: AudioObjectID

    init(inputEndpoint: AudioObjectID, outputEndpoint: AudioObjectID) {
        self.inputEndpoint = inputEndpoint
        self.outputEndpoint = outputEndpoint
    }

    mutating func observe(role: CaptureOutputType, endpointID: AudioObjectID) -> DeviceChangeAction {
        switch role {
        case .microphone:
            guard endpointID != inputEndpoint else { return .none }
            inputEndpoint = endpointID
            return .rebindMicrophone
        case .audio:
            guard endpointID != outputEndpoint else { return .none }
            outputEndpoint = endpointID
            return .boundaryOnly
        }
    }
}

public enum PcmConverter {
    public static func convertPlanarBytes(_ planes: [[Float]], channels: Int) -> [Float] {
        guard channels > 0, planes.count == channels, let frames = planes.first?.count,
              planes.allSatisfy({ $0.count == frames }) else { return [] }
        var out = [Float]()
        out.reserveCapacity(frames * channels)
        for frame in 0..<frames {
            for ch in 0..<channels {
                out.append(planes[ch][frame])
            }
        }
        return out
    }
    public static func convertInterleaved(_ input: [Float], inputChannels: Int, outputChannels: Int) -> [Float] {
        guard inputChannels > 0, outputChannels > 0 else { return [] }
        if inputChannels == outputChannels {
            let validCount = input.count - (input.count % inputChannels)
            return validCount == input.count ? input : Array(input[0..<validCount])
        }
        let frames = input.count / inputChannels
        guard frames > 0 else { return [] }
        var out = [Float]()
        out.reserveCapacity(frames * outputChannels)
        if outputChannels == 1 {
            let inv = 1.0 / Float(inputChannels)
            for frame in 0..<frames {
                let base = frame * inputChannels
                var sum: Float = 0
                for ch in 0..<inputChannels {
                    sum += input[base + ch]
                }
                out.append(sum * inv)
            }
            return out
        }
        if inputChannels == 1 {
            for frame in 0..<frames {
                let s = input[frame]
                for _ in 0..<outputChannels {
                    out.append(s)
                }
            }
            return out
        }
        for frame in 0..<frames {
            let base = frame * inputChannels
            for ch in 0..<outputChannels {
                out.append(ch < inputChannels ? input[base + ch] : 0)
            }
        }
        return out
    }

    public static func convertPlanar(_ input: [[Float]], outputChannels: Int) -> [Float] {
        guard let frames = input.first?.count, outputChannels > 0, !input.isEmpty,
              input.allSatisfy({ $0.count >= frames }) else { return [] }
        let (capacity, overflow) = frames.multipliedReportingOverflow(by: outputChannels)
        guard !overflow else { return [] }
        var out = [Float]()
        out.reserveCapacity(capacity)
        if outputChannels == 1 {
            let inv = 1.0 / Float(input.count)
            for index in 0..<frames {
                var sum: Float = 0
                for ch in 0..<input.count {
                    sum += input[ch][index]
                }
                out.append(sum * inv)
            }
            return out
        }
        if input.count == 1 {
            for index in 0..<frames {
                let s = input[0][index]
                for _ in 0..<outputChannels {
                    out.append(s)
                }
            }
            return out
        }
        for frame in 0..<frames {
            for ch in 0..<outputChannels {
                out.append(ch < input.count ? input[ch][frame] : 0)
            }
        }
        return out
    }

    public static func resample(_ input: [Float], channels: Int, inputRate: Double, outputRate: Double) -> [Float] {
        guard channels > 0,
              inputRate.isFinite, outputRate.isFinite,
              inputRate >= 1_000, inputRate <= 768_000,
              outputRate >= 1_000, outputRate <= 768_000 else { return [] }
        if inputRate == outputRate { return input }
        let frames = input.count / channels
        guard frames > 0 else { return [] }
        let scaledFrames = (Double(frames) * outputRate / inputRate).rounded()
        guard scaledFrames.isFinite, scaledFrames >= 1.0, scaledFrames < Double(Int.max) else { return [] }
        let outputFrames = Int(scaledFrames)
        let (capacity, overflow) = outputFrames.multipliedReportingOverflow(by: channels)
        guard !overflow, outputFrames > 0 else { return [] }
        let ratio = inputRate / outputRate
        var out = [Float]()
        out.reserveCapacity(capacity)
        let maxFrameIndex = Double(frames - 1)
        for outputFrame in 0..<outputFrames {
            let srcPos = Double(outputFrame) * ratio
            let floored = min(maxFrameIndex, max(0.0, srcPos.rounded(.down)))
            let idx0 = Int(floored)
            let idx1 = min(frames - 1, idx0 + 1)
            let frac = Float(srcPos - Double(idx0))
            let base0 = idx0 * channels
            let base1 = idx1 * channels
            for ch in 0..<channels {
                let s0 = input[base0 + ch]
                let s1 = input[base1 + ch]
                out.append(s0 + (s1 - s0) * frac)
            }
        }
        return out
    }
}

public final class DeviceBoundaryTracker {
    private var deviceID: String?
    public init(initialDeviceID: String?) { deviceID = initialDeviceID }
    public func installBaseline(defaultDeviceID: String?) { deviceID = defaultDeviceID }
    public func update(defaultDeviceID: String?) -> Bool {
        guard deviceID != defaultDeviceID else { return false }
        deviceID = defaultDeviceID
        return true
    }
}

public struct PcmLayout {
    private let isFloat32: Bool
    private let channels: Int
    private let interleaved: Bool
    private let bytesPerFrame: Int
    public var isSupported: Bool {
        isFloat32 && channels > 0 && channels <= 32 && bytesPerFrame == (interleaved ? channels * 4 : 4)
    }
    public static func float32(channels: Int, interleaved: Bool, bytesPerFrame: Int) -> Self { Self(isFloat32: true, channels: channels, interleaved: interleaved, bytesPerFrame: bytesPerFrame) }
    public static func signedInteger(channels: Int) -> Self { Self(isFloat32: false, channels: channels, interleaved: true, bytesPerFrame: channels * 2) }
}
