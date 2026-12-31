import AppKit
import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!
    private var popover: NSPopover!
    private var dashboardWindow: NSWindow?
    private var settingsWindow: NSWindow?
    private var bridge: SlateLinkBridge!

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        bridge = SlateLinkBridge()

        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let button = statusItem.button {
            let icon = Self.makeMenuBarIcon()
            button.image = icon
            button.action = #selector(togglePopover)
            button.target = self
        }

        popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = NSHostingController(
            rootView: MenuBarView(
                bridge: bridge,
                openDashboard: { [weak self] in self?.showDashboard() },
                openSettings: { [weak self] in self?.showSettings() }
            )
        )

        // Show the full warm Companion Dashboard immediately on launch without an arbitrary delay
        // that races with WindowServer activation on LSUIElement -> .regular promotion.
        showDashboard()
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.dashboardWindow?.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showDashboard()
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        bridge?.shutdown()
    }

    /// Draws a monochrome template silhouette matching the canonical SlateLink dual-display icon.
    private static func makeMenuBarIcon() -> NSImage {
        let size = NSSize(width: 18, height: 18)
        let image = NSImage(size: size, flipped: true) { _ in
            // Map the 64x64 icon coordinate space (cropped tightly to glyph bounds 8..56) into 18x18.
            let minCoord: CGFloat = 8.0
            let span: CGFloat = 48.0
            let s = size.width / span
            let lineWidth: CGFloat = 1.25

            func mappedRect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> NSRect {
                NSRect(x: (x - minCoord) * s, y: (y - minCoord) * s, width: w * s, height: h * s)
            }

            let radius = 4.0 * s
            NSColor.black.setStroke()

            // Primary Mac display
            let primary = NSBezierPath(roundedRect: mappedRect(11.0, 15.0, 30.5, 21.5), xRadius: radius, yRadius: radius)
            primary.lineWidth = lineWidth
            primary.lineJoinStyle = .round
            primary.stroke()

            // Stand bar
            let stand = NSBezierPath()
            stand.move(to: NSPoint(x: (19.0 - minCoord) * s, y: (43.0 - minCoord) * s))
            stand.line(to: NSPoint(x: (25.0 - minCoord) * s, y: (43.0 - minCoord) * s))
            stand.lineWidth = lineWidth
            stand.lineCapStyle = .round
            stand.stroke()

            // Foreground linked secondary display (clear behind it so overlap reads cleanly)
            let secondary = NSBezierPath(roundedRect: mappedRect(28.5, 27.5, 24.5, 19.5), xRadius: radius, yRadius: radius)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current?.cgContext.setBlendMode(.clear)
            secondary.fill()
            NSGraphicsContext.restoreGraphicsState()

            secondary.lineWidth = lineWidth
            secondary.lineJoinStyle = .round
            secondary.stroke()

            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "SlateLink"
        return image
    }

    @objc private func togglePopover() {
        if popover.isShown {
            popover.performClose(nil)
        } else if let button = statusItem.button {
            bridge.refresh()
            popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            popover.contentViewController?.view.window?.makeKey()
            NSApp.activate(ignoringOtherApps: true)
        }
    }

    private func showDashboard() {
        popover?.performClose(nil)
        if dashboardWindow == nil {
            let win = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 920, height: 640),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                backing: .buffered,
                defer: false
            )
            win.title = "SlateLink"
            win.titleVisibility = .hidden
            win.titlebarAppearsTransparent = true
            win.minSize = NSSize(width: 840, height: 560)
            win.backgroundColor = WarmPalette.canvasNS
            win.center()
            win.contentViewController = NSHostingController(rootView: DashboardView(bridge: bridge))
            win.isReleasedWhenClosed = false
            dashboardWindow = win
        }
        dashboardWindow?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        bridge.refreshPermissions()
        bridge.refresh()
    }

    private func showSettings() {
        popover?.performClose(nil)
        bridge.refreshPermissions()
        if settingsWindow == nil {
            let win = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 520, height: 480),
                styleMask: [.titled, .closable, .miniaturizable],
                backing: .buffered,
                defer: false
            )
            win.title = "SlateLink Settings"
            win.center()
            win.contentViewController = NSHostingController(rootView: SettingsView(bridge: bridge))
            win.isReleasedWhenClosed = false
            settingsWindow = win
        }
        settingsWindow?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = AppDelegate()
    app.delegate = delegate
    app.run()
}
