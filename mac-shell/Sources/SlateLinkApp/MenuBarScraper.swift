import Foundation
import AppKit
import ApplicationServices

/// Scrapes the frontmost macOS app's live menu bar shortcuts via Accessibility APIs
/// so SlateLink's Macro Deck auto-adapts to any app without manual grid authoring.
enum MenuBarScraper {
    struct ScrapedMacro: Encodable {
        let id: String
        let label: String
        let shortcut_hint: String
        let key: String
        let modifiers: [String]
        let category: String
    }

    static func scrapeFrontmostApp() -> (appName: String, items: [ScrapedMacro]) {
        guard let app = NSWorkspace.shared.frontmostApplication else {
            return ("macOS System", [])
        }
        let appName = app.localizedName ?? "macOS System"
        guard AXIsProcessTrusted() else {
            return (appName, [])
        }

        let axApp = AXUIElementCreateApplication(app.processIdentifier)
        var menuBarRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(axApp, kAXMenuBarAttribute as CFString, &menuBarRef) == .success,
              let menuBar = menuBarRef
        else {
            return (appName, [])
        }

        var topItemsRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(menuBar as! AXUIElement, kAXChildrenAttribute as CFString, &topItemsRef) == .success,
              let topItems = topItemsRef as? [AXUIElement]
        else {
            return (appName, [])
        }

        var results: [ScrapedMacro] = []
        var seen = Set<String>()

        for menuTitleEl in topItems.prefix(8) {
            let category = (copyStringAttr(menuTitleEl, kAXTitleAttribute as String) ?? "menu").lowercased()
            if category == "apple" || category.isEmpty { continue }

            var subRef: CFTypeRef?
            guard AXUIElementCopyAttributeValue(menuTitleEl, kAXChildrenAttribute as CFString, &subRef) == .success,
                  let subArr = subRef as? [AXUIElement],
                  let menuEl = subArr.first
            else { continue }

            var childrenRef: CFTypeRef?
            guard AXUIElementCopyAttributeValue(menuEl, kAXChildrenAttribute as CFString, &childrenRef) == .success,
                  let children = childrenRef as? [AXUIElement]
            else { continue }

            for item in children {
                if results.count >= 16 { break }
                guard
                    let title = copyStringAttr(item, kAXTitleAttribute as String),
                    !title.isEmpty,
                    let cmdChar = copyStringAttr(item, kAXMenuItemCmdCharAttribute as String),
                    cmdChar.count == 1
                else { continue }

                let modRaw = copyIntAttr(item, kAXMenuItemCmdModifiersAttribute as String) ?? 0
                let (mods, hintPrefix) = decodeModifiers(modRaw)
                let key = cmdChar.lowercased()
                let sig = "\(title)|\(hintPrefix)\(cmdChar)"
                if seen.contains(sig) { continue }
                seen.insert(sig)

                results.append(ScrapedMacro(
                    id: "ax_\(results.count)_\(key)",
                    label: title.replacingOccurrences(of: "…", with: ""),
                    shortcut_hint: "\(hintPrefix)\(cmdChar.uppercased())",
                    key: key,
                    modifiers: mods,
                    category: category
                ))
            }
        }
        return (appName, results)
    }

    private static func decodeModifiers(_ mask: Int) -> ([String], String) {
        // AXMenuItemCmdModifiers flags: 0=Cmd, 1=Shift, 2=Option, 4=Control, 8=NoCmd
        var mods: [String] = []
        var prefix = ""
        if (mask & 4) != 0 { mods.append("ctrl"); prefix += "⌃" }
        if (mask & 2) != 0 { mods.append("alt"); prefix += "⌥" }
        if (mask & 1) != 0 { mods.append("shift"); prefix += "⇧" }
        if (mask & 8) == 0 { mods.append("cmd"); prefix += "⌘" }
        return (mods, prefix)
    }

    private static func copyStringAttr(_ el: AXUIElement, _ attr: String) -> String? {
        var val: CFTypeRef?
        guard AXUIElementCopyAttributeValue(el, attr as CFString, &val) == .success else { return nil }
        return val as? String
    }

    private static func copyIntAttr(_ el: AXUIElement, _ attr: String) -> Int? {
        var val: CFTypeRef?
        guard AXUIElementCopyAttributeValue(el, attr as CFString, &val) == .success else { return nil }
        if let num = val as? NSNumber { return num.intValue }
        return nil
    }
}
