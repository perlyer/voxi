import XCTest
@testable import VoxiCapture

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
}
