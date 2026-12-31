import AppKit
import SwiftUI

/// Single source of truth for SlateLink's warm studio palette on macOS,
/// matching the CSS custom properties in `web-client/styles.css`.
enum WarmPalette {
    static let canvas = Color(red: 0.980, green: 0.973, blue: 0.961)        // #FAF8F5 (--cream)
    static let canvasNS = NSColor(red: 0.980, green: 0.973, blue: 0.961, alpha: 1.0)
    static let sidebar = Color(red: 0.949, green: 0.929, blue: 0.902)       // #F2EDE6 (--cream-deep)
    static let subtle = Color(red: 0.949, green: 0.929, blue: 0.902)        // #F2EDE6 (--cream-deep)
    static let card = Color.white                                           // #FFFFFF (--card)
    static let border = Color(red: 0.906, green: 0.882, blue: 0.847)        // #E7E1D8 (--border)
    static let ink = Color(red: 0.110, green: 0.098, blue: 0.090)           // #1C1917 (--ink)
    static let inkSecondary = Color(red: 0.361, green: 0.329, blue: 0.298)  // #5C544C (--ink-2)
    static let accent = Color(red: 0.925, green: 0.357, blue: 0.165)        // #EC5B2A (--accent)
    static let accentDark = Color(red: 0.839, green: 0.286, blue: 0.102)    // #D6491A (AA contrast w/ white)
    static let accentSoft = Color(red: 0.992, green: 0.933, blue: 0.910)    // #FDEEE8 (--accent-soft)
    static let amber = Color(red: 0.949, green: 0.616, blue: 0.220)         // #F29D38
    static let amberText = Color(red: 0.541, green: 0.294, blue: 0.000)     // #8A4B00 (AA contrast on amberSoft)
    static let amberSoft = Color(red: 0.992, green: 0.945, blue: 0.863)     // #FDF1DC
    static let ok = Color(red: 0.059, green: 0.408, blue: 0.259)            // #0F6842 (AA contrast on okSoft)
    static let okSoft = Color(red: 0.890, green: 0.961, blue: 0.925)        // #E3F5EC
    static let err = Color(red: 0.651, green: 0.149, blue: 0.114)           // #A6261D (AA contrast on errSoft)
    static let errSoft = Color(red: 0.992, green: 0.918, blue: 0.910)       // #FDEAE8

    @MainActor
    static func statusColor(for bridge: SlateLinkBridge) -> Color {
        if bridge.snapshot == nil || bridge.isPaused || !bridge.screenRecordingGranted {
            return amber
        }
        if let count = bridge.snapshot?.active_sessions.count, count > 0 {
            return accent
        }
        return ok
    }
}
