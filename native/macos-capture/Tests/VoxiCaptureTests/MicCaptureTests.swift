import CoreAudio
import XCTest
@testable import VoxiCapture

private final class CallbackStressContext: @unchecked Sendable {
    let lock = NSLock()
    let entered = DispatchSemaphore(value: 0)
    let release = DispatchSemaphore(value: 0)
    var freed = false
    var useAfterFreeCount = 0
    var callbackCount = 0
    var holdInsideCallback = false
}

final class MicCaptureTests: XCTestCase {
    func testStartReturnsPermissionDeniedWithoutScreenCaptureKit() {
        let session = MicOnlySession(
            context: nil,
            pcmCallback: { _, _, _, _ in },
            microphoneAccessCheck: { false }
        )
        XCTAssertEqual(session.start(), -10)
        XCTAssertEqual(session.stop(), 0)
    }

    func testStopIsIdempotentWhenNotStarted() {
        let session = MicOnlySession(
            context: nil,
            pcmCallback: { _, _, _, _ in },
            microphoneAccessCheck: { true }
        )
        XCTAssertEqual(session.stop(), 0)
        XCTAssertEqual(session.stop(), 0)
    }

    func testStopWaitsForInFlightCallbackAndPreventsUseAfterFree() {
        let ctx = CallbackStressContext()
        ctx.holdInsideCallback = true
        let opaqueCtx = Unmanaged.passUnretained(ctx).toOpaque()

        let session = MicOnlySession(
            context: opaqueCtx,
            pcmCallback: { rawCtx, _, _, _ in
                guard let rawCtx else { return }
                let state = Unmanaged<CallbackStressContext>.fromOpaque(rawCtx).takeUnretainedValue()
                let shouldHold: Bool = state.lock.withLock {
                    state.callbackCount += 1
                    if state.freed {
                        state.useAfterFreeCount += 1
                    }
                    return state.holdInsideCallback
                }
                if shouldHold {
                    state.entered.signal()
                    _ = state.release.wait(timeout: .now() + .seconds(5))
                    state.lock.withLock {
                        if state.freed {
                            state.useAfterFreeCount += 1
                        }
                    }
                }
            },
            microphoneAccessCheck: { true }
        )
        session.setCallbacksActiveForTesting(true)

        let samples: [Float] = [0.25, -0.25, 0.5, -0.5]
        let callbackDone = expectation(description: "in-flight callback completed")
        DispatchQueue.global(qos: .userInitiated).async {
            samples.withUnsafeBufferPointer { ptr in
                if let base = ptr.baseAddress {
                    session.deliverPcmSamples(base, frameCount: UInt32(samples.count), sampleRate: 48_000)
                }
            }
            callbackDone.fulfill()
        }

        XCTAssertEqual(ctx.entered.wait(timeout: .now() + .seconds(2)), .success)

        let stopReturned = LockedBox(false)
        let stopDone = expectation(description: "stop returned after callback drained")
        DispatchQueue.global(qos: .userInitiated).async {
            _ = session.stop()
            stopReturned.set(true)
            ctx.lock.withLock {
                ctx.freed = true
            }
            stopDone.fulfill()
        }

        // Give stop() a moment to contend on callbackLock; it must NOT return while callback is in flight.
        Thread.sleep(forTimeInterval: 0.05)
        XCTAssertFalse(stopReturned.get(), "stop() must wait for in-flight pcmCallback to finish")

        ctx.release.signal()
        wait(for: [callbackDone, stopDone], timeout: 3.0)

        // Any late delivery attempt after stop() must be silently ignored.
        samples.withUnsafeBufferPointer { ptr in
            if let base = ptr.baseAddress {
                session.deliverPcmSamples(base, frameCount: UInt32(samples.count), sampleRate: 48_000)
            }
        }

        let uafCount = ctx.lock.withLock { ctx.useAfterFreeCount }
        XCTAssertEqual(uafCount, 0, "pcmCallback must never observe freed context after stop()")
    }

    func testConcurrentCallbackDeliveryAndStopStress() {
        for _ in 0..<40 {
            let ctx = CallbackStressContext()
            let opaqueCtx = Unmanaged.passUnretained(ctx).toOpaque()
            let session = MicOnlySession(
                context: opaqueCtx,
                pcmCallback: { rawCtx, _, _, _ in
                    guard let rawCtx else { return }
                    let state = Unmanaged<CallbackStressContext>.fromOpaque(rawCtx).takeUnretainedValue()
                    state.lock.withLock {
                        state.callbackCount += 1
                        if state.freed {
                            state.useAfterFreeCount += 1
                        }
                    }
                },
                microphoneAccessCheck: { true }
            )
            session.setCallbacksActiveForTesting(true)

            let group = DispatchGroup()
            let keepPushing = LockedBox(true)
            for _ in 0..<4 {
                group.enter()
                DispatchQueue.global(qos: .userInitiated).async {
                    let buf: [Float] = [0.1, 0.2, 0.3, 0.4]
                    buf.withUnsafeBufferPointer { ptr in
                        guard let base = ptr.baseAddress else { return }
                        while keepPushing.get() {
                            session.deliverPcmSamples(base, frameCount: 4, sampleRate: 48_000)
                        }
                    }
                    group.leave()
                }
            }

            Thread.sleep(forTimeInterval: 0.005)
            XCTAssertEqual(session.stop(), 0)
            // Mirror Rust Box::from_raw right after voxi_mic_stop returns.
            ctx.lock.withLock {
                ctx.freed = true
            }
            Thread.sleep(forTimeInterval: 0.005)
            keepPushing.set(false)
            group.wait()

            let uafCount = ctx.lock.withLock { ctx.useAfterFreeCount }
            XCTAssertEqual(uafCount, 0)
        }
    }

    func testMatchInputDeviceIDPrefersUIDThenCaseInsensitiveNameThenNilFallback() {
        let candidates = [
            AudioInputDeviceDescriptor(uid: "BuiltInMicrophoneDevice", name: "MacBook Pro Microphone", id: 42),
            AudioInputDeviceDescriptor(uid: "USB-1234-Headset", name: "AirPods Pro", id: 99),
        ]

        XCTAssertEqual(
            MicOnlySession.matchInputDeviceID(preferred: "USB-1234-Headset", candidates: candidates),
            99
        )
        XCTAssertEqual(
            MicOnlySession.matchInputDeviceID(preferred: "airpods pro", candidates: candidates),
            99
        )
        XCTAssertEqual(
            MicOnlySession.matchInputDeviceID(preferred: "  MacBook Pro Microphone  ", candidates: candidates),
            42
        )
        XCTAssertNil(
            MicOnlySession.matchInputDeviceID(preferred: "Unplugged USB Mic", candidates: candidates)
        )
        XCTAssertNil(
            MicOnlySession.matchInputDeviceID(preferred: "   ", candidates: candidates)
        )
    }

    func testAwaitAuthorizationReturnsFalseOnTimeoutAndRespectsGrant() {
        XCTAssertTrue(MicOnlySession.awaitAuthorization(timeout: .seconds(1)) { done in
            DispatchQueue.global().async { done(true) }
        })
        XCTAssertFalse(MicOnlySession.awaitAuthorization(timeout: .seconds(1)) { done in
            DispatchQueue.global().async { done(false) }
        })

        // Simulate late callback arriving after timeout; must return false without data race.
        let lateDone = expectation(description: "late callback ran safely after timeout")
        let result = MicOnlySession.awaitAuthorization(timeout: .milliseconds(30)) { done in
            DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(80)) {
                done(true)
                lateDone.fulfill()
            }
        }
        XCTAssertFalse(result)
        wait(for: [lateDone], timeout: 1.0)
    }
}
