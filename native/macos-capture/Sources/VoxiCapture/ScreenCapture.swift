import AppKit
import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit
import Vision

private let voxiScreenCaptureQueue = DispatchQueue(label: "io.github.perlyer.voxi.screen-capture", qos: .utility)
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
    var code: Int32 = -3
    var image: CGImage?
    var appName: String?
    var windowTitle: String?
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

private func backingScaleForRect(_ rect: CGRect) -> Double? {
    guard rect.width > 1.0, rect.height > 1.0 else {
        return nil
    }
    return onMainThreadSync {
        var bestScale: Double?
        var bestArea: CGFloat = 0
        for screen in NSScreen.screens {
            guard let num = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else {
                continue
            }
            let cgBounds = CGDisplayBounds(CGDirectDisplayID(num.uint32Value))
            let inter = cgBounds.intersection(rect)
            if !inter.isNull {
                let area = inter.width * inter.height
                if area > bestArea {
                    bestArea = area
                    bestScale = Double(screen.backingScaleFactor)
                }
            }
        }
        return bestScale
    }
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
    outLen: UnsafeMutablePointer<Int>?,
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

    let outcome = CaptureTaskOutcome()
    outcome.appName = frontMeta?.appName
    outcome.windowTitle = frontMeta?.windowTitle

    let semaphore = DispatchSemaphore(value: 0)
    final class TaskHolder: @unchecked Sendable {
        var task: Task<Void, Never>?
    }
    let holder = TaskHolder()
    voxiScreenCaptureQueue.async {
        holder.task = Task {
            defer { semaphore.signal() }
            do {
                var content = try await shareableContentCache.get(forceRefresh: false)
                var filter: SCContentFilter?
                var targetW = 1920
                var targetH = 1080

                var isSingleWindow = false
                var targetBounds = frontMeta?.bounds ?? .zero
                if scopeActiveWindow, let meta = frontMeta, meta.windowID != kCGNullWindowID {
                    var scWindow = content.windows.first(where: { $0.windowID == meta.windowID })
                    if scWindow == nil {
                        content = try await shareableContentCache.get(forceRefresh: true)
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
                let pixelScale = max(1.0, backingScaleForRect(targetBounds) ?? filterScale)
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

                outcome.image = try await SCScreenshotManager.captureImage(contentFilter: activeFilter, configuration: config)
                outcome.code = 0
            } catch {
                await shareableContentCache.invalidate()
                outcome.code = mapCaptureError(error)
            }
        }
    }

    let waited = semaphore.wait(timeout: .now() + .seconds(5))
    if waited == .timedOut {
        holder.task?.cancel()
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
        outRgba?.pointee = rendered.ptr
        outLen?.pointee = rendered.len
        outWidth?.pointee = rendered.width
        outHeight?.pointee = rendered.height
        outAppName?.pointee = dupCString(outcome.appName)
        outWindowTitle?.pointee = dupCString(outcome.windowTitle)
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
    imageLen: Int,
    outText: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    outText?.pointee = nil
    guard let imageBytes, imageLen > 0 else { return -1 }

    return autoreleasepool {
        let data = Data(bytes: imageBytes, count: imageLen)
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
