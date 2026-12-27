import Foundation
#if canImport(FoundationModels)
import FoundationModels
#endif

private final class AppleAiOutcome: @unchecked Sendable {
    var ok: Int32 = 0
    var text: String?
    var error: String?
}

public func voxiAppleIntelligenceAvailableImpl() -> Int32 {
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        switch SystemLanguageModel.default.availability {
        case .available:
            return 1
        default:
            return 0
        }
    }
    #endif
    return 0
}

public func voxiAppleIntelligenceGenerateImpl(
    systemPromptRaw: UnsafePointer<CChar>?,
    userPromptRaw: UnsafePointer<CChar>?,
    outText: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    outText?.pointee = nil
    outError?.pointee = nil

    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        guard case .available = SystemLanguageModel.default.availability else {
            outError?.pointee = strdup("Apple Intelligence is not available on this Mac.")
            return -2
        }

        let sysPrompt = systemPromptRaw.map { String(cString: $0) } ?? ""
        let userPrompt = userPromptRaw.map { String(cString: $0) } ?? ""
        let outcome = AppleAiOutcome()
        let sem = DispatchSemaphore(value: 0)

        let task = Task.detached(priority: .userInitiated) {
            defer { sem.signal() }
            do {
                let session = LanguageModelSession(instructions: sysPrompt)
                let response = try await session.respond(to: userPrompt)
                outcome.text = response.content
                outcome.ok = 1
            } catch {
                outcome.error = error.localizedDescription
                outcome.ok = 0
            }
        }

        let waitRes = sem.wait(timeout: .now() + .seconds(90))
        if waitRes == .timedOut {
            task.cancel()
            outError?.pointee = strdup("Apple Intelligence request timed out.")
            return -3
        }
        if outcome.ok == 1, let text = outcome.text {
            outText?.pointee = strdup(text)
            return 0
        }
        outError?.pointee = strdup(outcome.error ?? "Apple Intelligence returned an empty response.")
        return -1
    }
    #endif

    outError?.pointee = strdup("Apple Intelligence requires macOS 26 or newer on Apple Silicon.")
    return -2
}

public func voxiAppleIntelligenceFreeImpl(ptr: UnsafeMutablePointer<CChar>?) {
    if let ptr { free(ptr) }
}
