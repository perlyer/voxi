import AppKit
import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit
import Vision

private let voxiCaptureBlackColor = CGColor(red: 0, green: 0, blue: 0, alpha: 1)

private actor ShareableContentCache {
    private var cached: SCShareableContent?
    private var cachedAt: Date = .distantPast

    func get(forceRefresh: Bool = false) async throws -> SCShareableContent {
        if !forceRefresh, let existing = cached, Date().timeIntervalSince(cachedAt) < 5.0 {
            return existing
        }
        let fresh = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        cached = fresh
        cachedAt = Date()
        return fresh
    }

    func invalidate() {
        cached = nil
        cachedAt = .distantPast
    }
}

private let shareableContentCache = ShareableContentCache()

private final class CaptureTaskOutcome: @unchecked Sendable {
    private let lock = NSLock()
    private var _code: Int32 = -3
    private var _image: CGImage?
    private var _appName: String?
    private var _windowTitle: String?

    var code: Int32 {
        get { lock.withLock { _code } }
        set { lock.withLock { _code = newValue } }
    }

    var image: CGImage? {
        get { lock.withLock { _image } }
        set { lock.withLock { _image = newValue } }
    }

    var appName: String? {
        get { lock.withLock { _appName } }
        set { lock.withLock { _appName = newValue } }
    }

    var windowTitle: String? {
        get { lock.withLock { _windowTitle } }
        set { lock.withLock { _windowTitle = newValue } }
    }
}

private func dupCString(_ value: String?) -> UnsafeMutablePointer<CChar>? {
    guard let value, !value.isEmpty else { return nil }
    return strdup(value)
}

private func parseExcludedApps(_ raw: UnsafePointer<CChar>?) -> [String] {
    var result = ["io.github.perlyer.voxi", "voxi"]
    guard let raw else { return result }
    let text = String(cString: raw)
    for line in text.split(whereSeparator: { $0 == "\n" || $0 == "," }) {
        let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !trimmed.isEmpty {
            result.append(trimmed)
        }
    }
    return result
}

private let systemOverlayApps: Set<String> = [
    "usernotificationcenter",
    "notificationcenter",
    "controlcenter",
    "spotlight",
    "dock",
    "windowmanager",
    "screensaverengine",
    "systemuiserver",
    "loginwindow",
]

private func isSystemOverlayApp(appName: String?, bundleId: String?) -> Bool {
    if let appName {
        let lower = appName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if systemOverlayApps.contains(lower) {
            return true
        }
    }
    if let bundleId {
        let lower = bundleId.lowercased()
        if lower.hasPrefix("com.apple.notificationcenter")
            || lower.hasPrefix("com.apple.controlcenter")
            || lower.hasPrefix("com.apple.spotlight")
            || lower.hasPrefix("com.apple.usernotificationcenter")
            || lower == "com.apple.dock"
            || lower == "com.apple.systemuiserver"
        {
            return true
        }
    }
    return false
}

private func onMainThreadSync<T>(_ work: () -> T) -> T {
    if Thread.isMainThread {
        return work()
    }
    return DispatchQueue.main.sync(execute: work)
}

private struct DisplayScaleSnapshot: Sendable {
    let bounds: CGRect
    let scale: Double
}

private func snapshotDisplayScales() -> [DisplayScaleSnapshot] {
    let screensSnapshot: [DisplayScaleSnapshot] = onMainThreadSync {
        NSScreen.screens.compactMap { screen in
            guard let num = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else {
                return nil
            }
            let cgBounds = CGDisplayBounds(CGDirectDisplayID(num.uint32Value))
            let scale = Double(screen.backingScaleFactor)
            guard scale.isFinite, scale >= 1.0 else {
                return nil
            }
            return DisplayScaleSnapshot(bounds: cgBounds, scale: scale)
        }
    }
    if !screensSnapshot.isEmpty {
        return screensSnapshot
    }
    // Thread-safe CoreGraphics fallback if NSScreen enumeration is unavailable.
    var displayCount: UInt32 = 0
    guard CGGetActiveDisplayList(0, nil, &displayCount) == .success, displayCount > 0 else {
        return []
    }
    var displayIDs = [CGDirectDisplayID](repeating: 0, count: Int(displayCount))
    guard CGGetActiveDisplayList(displayCount, &displayIDs, &displayCount) == .success else {
        return []
    }
    return displayIDs.prefix(Int(displayCount)).compactMap { displayID in
        let bounds = CGDisplayBounds(displayID)
        guard let mode = CGDisplayCopyDisplayMode(displayID), mode.width > 0 else {
            return nil
        }
        let scale = Double(mode.pixelWidth) / Double(mode.width)
        guard scale.isFinite, scale >= 1.0 else {
            return nil
        }
        return DisplayScaleSnapshot(bounds: bounds, scale: scale)
    }
}

private func backingScaleForRect(_ rect: CGRect, snapshots: [DisplayScaleSnapshot]) -> Double? {
    guard rect.width > 1.0, rect.height > 1.0 else {
        return nil
    }
    var bestScale: Double?
    var bestArea: CGFloat = 0
    for snapshot in snapshots {
        let inter = snapshot.bounds.intersection(rect)
        if !inter.isNull {
            let area = inter.width * inter.height
            if area > bestArea {
                bestArea = area
                bestScale = snapshot.scale
            }
        }
    }
    return bestScale
}

private func bestDisplayForRect(_ rect: CGRect, displays: [SCDisplay]) -> SCDisplay? {
    guard !displays.isEmpty else { return nil }
    guard rect.width > 1.0, rect.height > 1.0 else { return displays.first }
    var bestDisplay = displays.first
    var bestArea: CGFloat = -1
    for display in displays {
        let inter = display.frame.intersection(rect)
        if !inter.isNull {
            let area = inter.width * inter.height
            if area > bestArea {
                bestArea = area
                bestDisplay = display
            }
        }
    }
    return bestDisplay
}

private func isVoxiApp(appName: String?, bundleId: String?) -> Bool {
    if let bundleId, bundleId.lowercased().contains("io.github.perlyer.voxi") {
        return true
    }
    if let appName, appName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == "voxi" {
        return true
    }
    return false
}

private func isPrivateWindowTitle(_ title: String?) -> Bool {
    guard let title else { return false }
    let lower = title.lowercased()
    return lower.contains("inprivate")
        || lower.contains("incognito")
        || lower.contains("private browsing")
        || lower.contains("приватный просмотр")
        || lower.contains("инкогнито")
}

private func matchesExcluded(appName: String?, bundleId: String?, windowTitle: String?, excluded: [String]) -> Bool {
    if isPrivateWindowTitle(windowTitle) {
        return true
    }
    let nameLower = appName?.lowercased() ?? ""
    let bundleLower = bundleId?.lowercased() ?? ""
    for pattern in excluded {
        if !nameLower.isEmpty && nameLower.contains(pattern) {
            return true
        }
        if !bundleLower.isEmpty && bundleLower.contains(pattern) {
            return true
        }
    }
    return false
}

private struct FrontmostWindowMeta: Sendable {
    var windowID: CGWindowID
    var appName: String?
    var bundleId: String?
    var windowTitle: String?
    var bounds: CGRect
}

private func frontmostWindowMetadata() -> FrontmostWindowMeta? {
    let (frontPid, frontName, frontBundle) = onMainThreadSync {
        let frontApp = NSWorkspace.shared.frontmostApplication
        return (frontApp?.processIdentifier, frontApp?.localizedName, frontApp?.bundleIdentifier)
    }
    let frontIsVoxi = isVoxiApp(appName: frontName, bundleId: frontBundle) || isSystemOverlayApp(appName: frontName, bundleId: frontBundle)

    guard let infoList = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else {
        return nil
    }

    if frontIsVoxi {
        // When Voxi is active (e.g. clicking in-app Snap / Quick Annotate), pick the topmost
        // non-Voxi normal window behind Voxi; if none exists, caller falls back to full display.
        for entry in infoList {
            let layer = entry[kCGWindowLayer as String] as? Int ?? -1
            if layer != 0 { continue }
            guard let ownerPid = entry[kCGWindowOwnerPID as String] as? pid_t else { continue }
            if let frontPid, ownerPid == frontPid { continue }
            guard let wid = entry[kCGWindowNumber as String] as? CGWindowID else { continue }
            var bounds = CGRect.zero
            if let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary {
                CGRectMakeWithDictionaryRepresentation(boundsDict, &bounds)
            }
            if bounds.width < 40 || bounds.height < 40 { continue }
            let running = NSRunningApplication(processIdentifier: ownerPid)
            let ownerName = (entry[kCGWindowOwnerName as String] as? String) ?? running?.localizedName
            let bundleId = running?.bundleIdentifier
            if isVoxiApp(appName: ownerName, bundleId: bundleId) || isSystemOverlayApp(appName: ownerName, bundleId: bundleId) { continue }
            let title = entry[kCGWindowName as String] as? String
            return FrontmostWindowMeta(
                windowID: wid,
                appName: ownerName,
                bundleId: bundleId,
                windowTitle: title,
                bounds: bounds
            )
        }
        return nil
    }

    for entry in infoList {
        let layer = entry[kCGWindowLayer as String] as? Int ?? -1
        if layer != 0 { continue }
        let ownerPid = entry[kCGWindowOwnerPID as String] as? pid_t
        if let frontPid, ownerPid != frontPid { continue }
        guard let wid = entry[kCGWindowNumber as String] as? CGWindowID else { continue }
        var bounds = CGRect.zero
        if let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary {
            CGRectMakeWithDictionaryRepresentation(boundsDict, &bounds)
        }
        if bounds.width < 40 || bounds.height < 40 { continue }
        let ownerName = (entry[kCGWindowOwnerName as String] as? String) ?? frontName
        let title = entry[kCGWindowName as String] as? String
        return FrontmostWindowMeta(
            windowID: wid,
            appName: ownerName,
            bundleId: frontBundle,
            windowTitle: title,
            bounds: bounds
        )
    }

    if let frontName {
        return FrontmostWindowMeta(
            windowID: kCGNullWindowID,
            appName: frontName,
            bundleId: frontBundle,
            windowTitle: nil,
            bounds: .zero
        )
    }
    return nil
}

private func renderRgba8(_ cgImage: CGImage, maxDimension: UInt32) -> (width: UInt32, height: UInt32, ptr: UnsafeMutablePointer<UInt8>, len: Int)? {
    let srcW = cgImage.width
    let srcH = cgImage.height
    guard srcW > 0, srcH > 0 else { return nil }

    let cap = max(64, Int(maxDimension))
    let longest = max(srcW, srcH)
    let scale = longest > cap ? Double(cap) / Double(longest) : 1.0
    let dstW = max(1, Int((Double(srcW) * scale).rounded()))
    let dstH = max(1, Int((Double(srcH) * scale).rounded()))
    let bytesPerRow = dstW * 4
    let byteCount = bytesPerRow * dstH

    guard let rawPtr = calloc(byteCount, 1)?.assumingMemoryBound(to: UInt8.self) else {
        return nil
    }

    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    guard let ctx = CGContext(
        data: rawPtr,
        width: dstW,
        height: dstH,
        bitsPerComponent: 8,
        bytesPerRow: bytesPerRow,
        space: colorSpace,
        bitmapInfo: bitmapInfo
    ) else {
        free(rawPtr)
        return nil
    }

    let drawRect = CGRect(x: 0, y: 0, width: dstW, height: dstH)
    ctx.setFillColor(red: 0, green: 0, blue: 0, alpha: 1)
    ctx.fill(drawRect)
    ctx.interpolationQuality = (dstW == srcW && dstH == srcH) ? .none : .high
    ctx.draw(cgImage, in: drawRect)
    return (UInt32(dstW), UInt32(dstH), rawPtr, byteCount)
}

private func mapCaptureError(_ error: Error) -> Int32 {
    let nsErr = error as NSError
    if nsErr.domain == SCStreamErrorDomain {
        if nsErr.code == SCStreamError.userDeclined.rawValue {
            return -2
        }
    }
    let desc = nsErr.localizedDescription.lowercased()
    if desc.contains("declined") || desc.contains("permission") || desc.contains("not authorized") {
        return -2
    }
    return -3
}

public func voxiScreenCaptureFrameImpl(
    scopeActiveWindow: Bool,
    maxDimension: UInt32,
    excludedAppsRaw: UnsafePointer<CChar>?,
    outRgba: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    outLen: UnsafeMutablePointer<UInt>?,
    outWidth: UnsafeMutablePointer<UInt32>?,
    outHeight: UnsafeMutablePointer<UInt32>?,
    outAppName: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    outWindowTitle: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    outRgba?.pointee = nil
    outLen?.pointee = 0
    outWidth?.pointee = 0
    outHeight?.pointee = 0
    outAppName?.pointee = nil
    outWindowTitle?.pointee = nil

    guard let outRgba, let outLen, let outWidth, let outHeight else {
        return -3
    }

    if !CGPreflightScreenCaptureAccess() {
        return -2
    }

    let excluded = parseExcludedApps(excludedAppsRaw)
    let frontMeta = frontmostWindowMetadata()
    if scopeActiveWindow, let meta = frontMeta {
        if matchesExcluded(appName: meta.appName, bundleId: meta.bundleId, windowTitle: meta.windowTitle, excluded: excluded) {
            return 2
        }
    }

    // Snapshot display scale factors BEFORE waiting on the semaphore so the detached
    // task never dispatches back onto DispatchQueue.main.sync (avoiding main-thread deadlock).
    let displayScales = snapshotDisplayScales()

    let outcome = CaptureTaskOutcome()
    outcome.appName = frontMeta?.appName
    outcome.windowTitle = frontMeta?.windowTitle

    let semaphore = DispatchSemaphore(value: 0)
    let task = Task.detached(priority: .utility) {
        defer { semaphore.signal() }
        do {
            try Task.checkCancellation()
            var content = try await shareableContentCache.get(forceRefresh: false)
            try Task.checkCancellation()
            var filter: SCContentFilter?
            var targetW = 1920
            var targetH = 1080

            var isSingleWindow = false
            var targetBounds = frontMeta?.bounds ?? .zero
            if scopeActiveWindow, let meta = frontMeta, meta.windowID != kCGNullWindowID {
                var scWindow = content.windows.first(where: { $0.windowID == meta.windowID })
                if scWindow == nil {
                    content = try await shareableContentCache.get(forceRefresh: true)
                    try Task.checkCancellation()
                    scWindow = content.windows.first(where: { $0.windowID == meta.windowID })
                }
                if let scWindow {
                    let winTitle = scWindow.title ?? meta.windowTitle
                    let winApp = scWindow.owningApplication?.applicationName ?? meta.appName
                    let winBundle = scWindow.owningApplication?.bundleIdentifier ?? meta.bundleId
                    if matchesExcluded(appName: winApp, bundleId: winBundle, windowTitle: winTitle, excluded: excluded) {
                        outcome.code = 2
                        return
                    }
                    outcome.appName = winApp
                    outcome.windowTitle = winTitle
                    filter = SCContentFilter(desktopIndependentWindow: scWindow)
                    isSingleWindow = true
                    targetBounds = scWindow.frame
                    targetW = max(1, Int(scWindow.frame.width.rounded()))
                    targetH = max(1, Int(scWindow.frame.height.rounded()))
                }
            }

            if filter == nil {
                guard let display = bestDisplayForRect(targetBounds, displays: content.displays) else {
                    outcome.code = -3
                    return
                }
                let excludedWindows = content.windows.filter { win in
                    matchesExcluded(
                        appName: win.owningApplication?.applicationName,
                        bundleId: win.owningApplication?.bundleIdentifier,
                        windowTitle: win.title,
                        excluded: excluded
                    )
                }
                filter = SCContentFilter(display: display, excludingWindows: excludedWindows)
                targetBounds = display.frame
                targetW = max(1, display.width)
                targetH = max(1, display.height)
            }

            guard let activeFilter = filter else {
                outcome.code = -3
                return
            }
            let filterScale = Double(activeFilter.pointPixelScale)
            // Always trust the exact backingScaleFactor of the display holding the window/display:
            // SCContentFilter.pointPixelScale can mistakenly report 2.0 from a built-in Retina display
            // for a window on a 1x external monitor, causing oversized IOSurface buffers with VRAM garbage.
            let pixelScale = max(1.0, backingScaleForRect(targetBounds, snapshots: displayScales) ?? filterScale)
            let contentRect = activeFilter.contentRect
            let srcW = contentRect.width > 1.0 ? Double(contentRect.width) * pixelScale : Double(targetW) * pixelScale
            let srcH = contentRect.height > 1.0 ? Double(contentRect.height) * pixelScale : Double(targetH) * pixelScale
            let cap = max(64.0, Double(maxDimension))
            let scale = max(srcW, srcH) > cap ? cap / max(srcW, srcH) : 1.0

            let rawW = max(2, Int((srcW * scale).rounded()))
            let rawH = max(2, Int((srcH * scale).rounded()))
            let evenW = max(2, rawW & ~1)
            let evenH = max(2, rawH & ~1)

            let config = SCStreamConfiguration()
            config.width = evenW
            config.height = evenH
            config.scalesToFit = true
            config.backgroundColor = voxiCaptureBlackColor
            config.showsCursor = false
            config.captureResolution = .best
            if isSingleWindow {
                config.ignoreShadowsSingleWindow = true
            }

            try Task.checkCancellation()
            outcome.image = try await SCScreenshotManager.captureImage(contentFilter: activeFilter, configuration: config)
            outcome.code = 0
        } catch is CancellationError {
            outcome.code = -3
        } catch {
            await shareableContentCache.invalidate()
            outcome.code = mapCaptureError(error)
        }
    }

    let waited = semaphore.wait(timeout: .now() + .seconds(5))
    if waited == .timedOut {
        task.cancel()
        return -3
    }
    if outcome.code != 0 {
        return outcome.code
    }
    guard let image = outcome.image else {
        return -3
    }

    return autoreleasepool {
        guard let rendered = renderRgba8(image, maxDimension: maxDimension) else {
            return -3
        }
        guard let renderedLen = UInt(exactly: rendered.len) else {
            free(rendered.ptr)
            return -3
        }
        outRgba.pointee = rendered.ptr
        outLen.pointee = renderedLen
        outWidth.pointee = rendered.width
        outHeight.pointee = rendered.height
        if let outAppName {
            outAppName.pointee = dupCString(outcome.appName)
        }
        if let outWindowTitle {
            outWindowTitle.pointee = dupCString(outcome.windowTitle)
        }
        return 0
    }
}

public func voxiScreenFreeFrameImpl(
    rgba: UnsafeMutablePointer<UInt8>?,
    appName: UnsafeMutablePointer<CChar>?,
    windowTitle: UnsafeMutablePointer<CChar>?
) {
    if let rgba { free(rgba) }
    if let appName { free(appName) }
    if let windowTitle { free(windowTitle) }
}

public func voxiScreenOcrImageImpl(
    imageBytes: UnsafePointer<UInt8>?,
    imageLen: UInt,
    outText: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    outText?.pointee = nil
    guard let imageBytes, let byteCount = Int(exactly: imageLen), byteCount > 0 else { return -1 }

    return autoreleasepool {
        let data = Data(bytes: imageBytes, count: byteCount)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
            return -1
        }

        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        request.recognitionLanguages = ["ru-RU", "en-US"]

        let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
        do {
            try handler.perform([request])
        } catch {
            return -2
        }

        let lines = (request.results ?? [])
            .compactMap { $0.topCandidates(1).first?.string }
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }

        if lines.isEmpty {
            return 0
        }
        let joined = lines.joined(separator: "\n")
        outText?.pointee = strdup(joined)
        return 0
    }
}

public func voxiScreenFreeTextImpl(text: UnsafeMutablePointer<CChar>?) {
    if let text { free(text) }
}
