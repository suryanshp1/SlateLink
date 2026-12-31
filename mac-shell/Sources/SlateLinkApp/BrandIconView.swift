import AppKit
import SwiftUI

/// Renders SlateLink's canonical app icon (`AppIcon.icns`) consistently across
/// the macOS Dashboard sidebar and menu bar popover with zero asset drift.
struct BrandIconView: View {
    let size: CGFloat

    private static let cachedIcon: NSImage = {
        Bundle.main.image(forResource: "AppIcon") ?? NSApp.applicationIconImage
    }()

    var body: some View {
        // AppIcon.icns follows the macOS HIG 824/1024 squircle grid; scale so the
        // visible icon body fills `size` optically while preserving its soft shadow.
        let canvasSize = size * (1024.0 / 824.0)
        Image(nsImage: Self.cachedIcon)
            .resizable()
            .interpolation(.high)
            .frame(width: canvasSize, height: canvasSize)
            .frame(width: size, height: size)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
