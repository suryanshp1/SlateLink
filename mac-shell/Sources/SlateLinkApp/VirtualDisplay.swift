import Foundation
import AppKit
import CoreGraphics
import ObjectiveC.runtime

/// Crash-safe runtime manager for CoreGraphics's private CGVirtualDisplay classes.
/// Applies real CGConfigureDisplayOrigin placement (Left/Right/Above/Below) and tears
/// down cleanly on Mac sleep or client disconnect.
final class VirtualDisplayManager {
    private var virtualDisplayObj: NSObject?
    private(set) var displayID: CGDirectDisplayID = 0
    private(set) var isActive = false
    private(set) var lastStatusMessage = "Not started"
    private(set) var probeSupported = false

    init() {
        self.probeSupported = Self.verifySelectors()
        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(handleWillSleep),
            name: NSWorkspace.willSleepNotification,
            object: nil
        )
    }

    deinit {
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        destroy()
    }

    static func verifySelectors() -> Bool {
        let classes = [
            "CGVirtualDisplayDescriptor",
            "CGVirtualDisplay",
            "CGVirtualDisplaySettings",
            "CGVirtualDisplayMode",
        ]
        for name in classes {
            guard NSClassFromString(name) != nil else { return false }
        }
        guard
            let settingsCls = NSClassFromString("CGVirtualDisplaySettings"),
            class_getInstanceMethod(settingsCls, NSSelectorFromString("setHiDPI:")) != nil,
            class_getInstanceMethod(settingsCls, NSSelectorFromString("setModes:")) != nil,
            let modeCls = NSClassFromString("CGVirtualDisplayMode"),
            class_getInstanceMethod(modeCls, NSSelectorFromString("initWithWidth:height:refreshRate:")) != nil,
            let displayCls = NSClassFromString("CGVirtualDisplay"),
            class_getInstanceMethod(displayCls, NSSelectorFromString("applySettings:")) != nil,
            let descCls = NSClassFromString("CGVirtualDisplayDescriptor"),
            class_getInstanceMethod(descCls, NSSelectorFromString("setName:")) != nil
        else {
            return false
        }
        return true
    }

    func enable(
        width: Int = 1920,
        height: Int = 1080,
        hiDPI: Bool = true,
        placement: String = "right",
        refreshRate: Double = 60.0
    ) {
        guard Self.verifySelectors() else {
            lastStatusMessage = "CGVirtualDisplay unavailable; using Mirror/Window fallback."
            isActive = false
            displayID = 0
            return
        }
        destroy()

        guard
            let descCls = NSClassFromString("CGVirtualDisplayDescriptor") as? NSObject.Type,
            let displayCls = NSClassFromString("CGVirtualDisplay") as? NSObject.Type,
            let settingsCls = NSClassFromString("CGVirtualDisplaySettings") as? NSObject.Type
        else {
            lastStatusMessage = "Failed to resolve virtual display classes."
            return
        }

        let safeW = max(640, min(3840, (width / 2) * 2))
        let safeH = max(480, min(2880, (height / 2) * 2))
        let effectiveHiDPI = hiDPI && safeW <= 2560 && safeH <= 1600
        let pixelW = effectiveHiDPI ? safeW * 2 : safeW
        let pixelH = effectiveHiDPI ? safeH * 2 : safeH
        let physW = safeH > safeW ? 194 : 345
        let physH = safeH > safeW ? 345 : 194
        let desc = descCls.init()
        desc.setValue("SlateLink Extended", forKey: "name")
        desc.setValue(pixelW, forKey: "maxPixelsWide")
        desc.setValue(pixelH, forKey: "maxPixelsHigh")
        desc.setValue(CGSize(width: physW, height: physH), forKey: "sizeInMillimeters")
        desc.setValue(0x1234, forKey: "vendorID")
        desc.setValue(0x5678, forKey: "productID")
        desc.setValue(1, forKey: "serialNum")
        desc.setValue(DispatchQueue.main, forKey: "queue")

        let initSel = NSSelectorFromString("initWithDescriptor:")
        guard displayCls.instancesRespond(to: initSel) else {
            lastStatusMessage = "CGVirtualDisplay initWithDescriptor: missing."
            return
        }

        // `alloc` returns +1 retained; `initWithDescriptor:` consumes that +1 and returns +1.
        // Use `takeUnretainedValue()` on `alloc` so ARC tracks only the single returned instance.
        guard let alloced = displayCls.perform(NSSelectorFromString("alloc"))?.takeUnretainedValue() as? NSObject else {
            lastStatusMessage = "CGVirtualDisplay allocation failed."
            return
        }
        guard let display = alloced.perform(initSel, with: desc)?.takeRetainedValue() as? NSObject else {
            lastStatusMessage = "macOS declined virtual display creation."
            return
        }

        let settings = settingsCls.init()
        if let modeCls = NSClassFromString("CGVirtualDisplayMode") as? NSObject.Type {
            let modeSel = NSSelectorFromString("initWithWidth:height:refreshRate:")
            if modeCls.instancesRespond(to: modeSel),
               let modeAlloc = modeCls.perform(NSSelectorFromString("alloc"))?.takeUnretainedValue() as? NSObject,
               let imp = class_getMethodImplementation(modeCls, modeSel) {
                typealias InitModeFn = @convention(c) (AnyObject, Selector, UInt, UInt, Double) -> Unmanaged<AnyObject>?
                let initFn = unsafeBitCast(imp, to: InitModeFn.self)
                let rate = refreshRate >= 110.0 ? 120.0 : 60.0
                if let modeObj = initFn(modeAlloc, modeSel, UInt(safeW), UInt(safeH), rate)?.takeRetainedValue() {
                    settings.setValue([modeObj], forKey: "modes")
                }
            }
        }
        settings.setValue(effectiveHiDPI ? 1 : 0, forKey: "hiDPI")
        let applySel = NSSelectorFromString("applySettings:")
        if display.responds(to: applySel) {
            _ = display.perform(applySel, with: settings)
        }

        self.virtualDisplayObj = display
        if let idVal = display.value(forKey: "displayID") as? UInt32 {
            self.displayID = idVal
            applyPlacement(placement, for: idVal)
        }
        self.isActive = true
        self.lastStatusMessage = "Active (\(safeW)x\(safeH), \(effectiveHiDPI ? "2x HiDPI" : "1x"), \(Int(refreshRate))Hz, \(placement))"
    }

    static func resolution(
        forScalePreset preset: String,
        clientWidth: Int? = nil,
        clientHeight: Int? = nil
    ) -> (width: Int, height: Int) {
        switch preset {
        case "larger":
            return (1440, 810)
        case "more_space":
            return (2240, 1260)
        case "4k":
            return (3840, 2160)
        case "match_client":
            if let cw = clientWidth, let ch = clientHeight, cw >= 320, ch >= 240 {
                let aspect = Double(cw) / Double(ch)
                if aspect >= 1.0 {
                    let targetH = 1080
                    let targetW = max(960, min(2560, Int((Double(targetH) * aspect).rounded())))
                    return ((targetW / 2) * 2, targetH)
                } else {
                    let targetW = 1080
                    let targetH = max(960, min(2240, Int((Double(targetW) / aspect).rounded())))
                    return (targetW, (targetH / 2) * 2)
                }
            }
            return (1920, 1080)
        default:
            return (1920, 1080)
        }
    }

    private(set) var activeScalePreset: String = "default"
    private(set) var activePlacement: String = "right"
    private(set) var activeClientSize: (Int, Int) = (0, 0)

    func enablePreset(
        preset: String,
        placement: String,
        clientWidth: Int? = nil,
        clientHeight: Int? = nil,
        refreshRate: Double = 60.0
    ) {
        let size = Self.resolution(forScalePreset: preset, clientWidth: clientWidth, clientHeight: clientHeight)
        activeScalePreset = preset
        activePlacement = placement
        activeClientSize = (size.width, size.height)
        enable(width: size.width, height: size.height, hiDPI: preset != "4k", placement: placement, refreshRate: refreshRate)
    }

    func applyPlacement(_ placement: String, for targetID: CGDirectDisplayID? = nil) {
        activePlacement = placement
        let vid = targetID ?? self.displayID
        guard vid != 0 else { return }
        let mainID = CGMainDisplayID()
        let mainBounds = CGDisplayBounds(mainID)
        let virtBounds = CGDisplayBounds(vid)
        guard virtBounds.width > 1 && virtBounds.height > 1 else { return }

        var originX = mainBounds.maxX
        var originY = mainBounds.minY
        switch placement {
        case "left":
            originX = mainBounds.minX - virtBounds.width
            originY = mainBounds.minY
        case "above":
            originX = mainBounds.minX
            originY = mainBounds.minY - virtBounds.height
        case "below":
            originX = mainBounds.minX
            originY = mainBounds.maxY
        default: // right
            originX = mainBounds.maxX
            originY = mainBounds.minY
        }

        var cfg: CGDisplayConfigRef?
        if CGBeginDisplayConfiguration(&cfg) == .success, let cfg = cfg {
            CGConfigureDisplayOrigin(cfg, vid, Int32(originX.rounded()), Int32(originY.rounded()))
            // Apply for the login session so all apps see the arranged display origin without persisting across reboots.
            CGCompleteDisplayConfiguration(cfg, .forSession)
        }
    }

    func destroy() {
        if virtualDisplayObj != nil {
            virtualDisplayObj = nil
            displayID = 0
            isActive = false
            lastStatusMessage = "Virtual display released."
        }
    }

    @objc private func handleWillSleep() {
        // Prevent overnight MacBook sleep battery drain per PRD
        destroy()
    }
}
