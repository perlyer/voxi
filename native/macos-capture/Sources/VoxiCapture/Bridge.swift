import Foundation

@_cdecl("voxi_capture_create")
public func voxi_capture_create(
    _ context: UnsafeMutableRawPointer?,
    _ event: VoxiCaptureEventCallback?,
    _ pcm: VoxiCapturePcmCallback?
) -> UnsafeMutableRawPointer? {
    guard let event, let pcm else { return nil }
    return Unmanaged.passRetained(CaptureSession(context: context, eventCallback: event, pcmCallback: pcm)).toOpaque()
}

@_cdecl("voxi_capture_set_microphone")
public func voxi_capture_set_microphone(_ handle: UnsafeMutableRawPointer?, _ microphoneUID: UnsafePointer<CChar>?) {
    guard let handle else { return }
    let uid = microphoneUID.map { String(cString: $0) }
    Unmanaged<CaptureSession>.fromOpaque(handle).takeUnretainedValue().setPreferredMicrophoneID(uid)
}

@_cdecl("voxi_capture_start")
public func voxi_capture_start(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<CaptureSession>.fromOpaque(handle).takeUnretainedValue().start()
}

@_cdecl("voxi_capture_stop")
public func voxi_capture_stop(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<CaptureSession>.fromOpaque(handle).takeUnretainedValue().stop()
}

@_cdecl("voxi_capture_destroy")
public func voxi_capture_destroy(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<CaptureSession>.fromOpaque(handle).release()
}

@_cdecl("voxi_screen_capture_frame")
public func voxi_screen_capture_frame(
    _ scopeActiveWindow: Int32,
    _ maxDimension: UInt32,
    _ excludedApps: UnsafePointer<CChar>?,
    _ outRgba: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<UInt>?,
    _ outWidth: UnsafeMutablePointer<UInt32>?,
    _ outHeight: UnsafeMutablePointer<UInt32>?,
    _ outAppName: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    _ outWindowTitle: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    voxiScreenCaptureFrameImpl(
        scopeActiveWindow: scopeActiveWindow != 0,
        maxDimension: maxDimension,
        excludedAppsRaw: excludedApps,
        outRgba: outRgba,
        outLen: outLen,
        outWidth: outWidth,
        outHeight: outHeight,
        outAppName: outAppName,
        outWindowTitle: outWindowTitle
    )
}

@_cdecl("voxi_screen_free_frame")
public func voxi_screen_free_frame(
    _ rgba: UnsafeMutablePointer<UInt8>?,
    _ appName: UnsafeMutablePointer<CChar>?,
    _ windowTitle: UnsafeMutablePointer<CChar>?
) {
    voxiScreenFreeFrameImpl(rgba: rgba, appName: appName, windowTitle: windowTitle)
}

@_cdecl("voxi_screen_ocr_image")
public func voxi_screen_ocr_image(
    _ imageBytes: UnsafePointer<UInt8>?,
    _ imageLen: UInt,
    _ outText: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    voxiScreenOcrImageImpl(imageBytes: imageBytes, imageLen: imageLen, outText: outText)
}

@_cdecl("voxi_screen_free_text")
public func voxi_screen_free_text(_ text: UnsafeMutablePointer<CChar>?) {
    voxiScreenFreeTextImpl(text: text)
}

@_cdecl("voxi_apple_intelligence_available")
public func voxi_apple_intelligence_available() -> Int32 {
    voxiAppleIntelligenceAvailableImpl()
}

@_cdecl("voxi_apple_intelligence_generate")
public func voxi_apple_intelligence_generate(
    _ systemPrompt: UnsafePointer<CChar>?,
    _ userPrompt: UnsafePointer<CChar>?,
    _ outText: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    _ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    voxiAppleIntelligenceGenerateImpl(
        systemPromptRaw: systemPrompt,
        userPromptRaw: userPrompt,
        outText: outText,
        outError: outError
    )
}

@_cdecl("voxi_apple_intelligence_free")
public func voxi_apple_intelligence_free(_ ptr: UnsafeMutablePointer<CChar>?) {
    voxiAppleIntelligenceFreeImpl(ptr: ptr)
}

@_cdecl("voxi_calendar_fetch_events")
public func voxi_calendar_fetch_events(
    _ fromMs: Int64,
    _ toMs: Int64,
    _ requestAccess: Int32,
    _ outJson: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    _ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    voxiCalendarFetchEventsImpl(
        fromMs: fromMs,
        toMs: toMs,
        requestAccess: requestAccess,
        outJson: outJson,
        outError: outError
    )
}

@_cdecl("voxi_calendar_free")
public func voxi_calendar_free(_ ptr: UnsafeMutablePointer<CChar>?) {
    voxiCalendarFreeImpl(ptr: ptr)
}

@_cdecl("voxi_send_notification")
public func voxi_send_notification(
    _ title: UnsafePointer<CChar>?,
    _ body: UnsafePointer<CChar>?
) -> Int32 {
    voxiSendNotificationImpl(titleRaw: title, bodyRaw: body)
}

@_cdecl("voxi_mic_create")
public func voxi_mic_create(
    _ context: UnsafeMutableRawPointer?,
    _ pcm: VoxiMicPcmCallback?
) -> UnsafeMutableRawPointer? {
    guard let pcm else { return nil }
    return Unmanaged.passRetained(MicOnlySession(context: context, pcmCallback: pcm)).toOpaque()
}

@_cdecl("voxi_mic_set_microphone")
public func voxi_mic_set_microphone(_ handle: UnsafeMutableRawPointer?, _ microphoneUID: UnsafePointer<CChar>?) {
    guard let handle else { return }
    let uid = microphoneUID.map { String(cString: $0) }
    Unmanaged<MicOnlySession>.fromOpaque(handle).takeUnretainedValue().setPreferredMicrophoneID(uid)
}

@_cdecl("voxi_mic_start")
public func voxi_mic_start(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<MicOnlySession>.fromOpaque(handle).takeUnretainedValue().start()
}

@_cdecl("voxi_mic_stop")
public func voxi_mic_stop(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<MicOnlySession>.fromOpaque(handle).takeUnretainedValue().stop()
}

@_cdecl("voxi_mic_destroy")
public func voxi_mic_destroy(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<MicOnlySession>.fromOpaque(handle).release()
}
