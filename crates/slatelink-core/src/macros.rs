use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroButton {
    pub id: String,
    pub label: String,
    pub shortcut_hint: String,
    pub key: String,
    pub modifiers: Vec<String>,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroDeck {
    pub app_name: String,
    pub auto_generated: bool,
    pub source: String, // "ax_menu_bar" or "preset"
    pub buttons: Vec<MacroButton>,
}

struct MacroButtonSpec {
    id: &'static str,
    label: &'static str,
    shortcut_hint: &'static str,
    key: &'static str,
    modifiers: &'static [&'static str],
    category: &'static str,
}

impl MacroButtonSpec {
    fn materialize(&self) -> MacroButton {
        MacroButton {
            id: self.id.to_string(),
            label: self.label.to_string(),
            shortcut_hint: self.shortcut_hint.to_string(),
            key: self.key.to_string(),
            modifiers: self.modifiers.iter().map(|s| (*s).to_string()).collect(),
            category: self.category.to_string(),
        }
    }
}

struct AppPreset {
    keywords: &'static [&'static str],
    buttons: &'static [MacroButtonSpec],
}

const fn spec(
    id: &'static str,
    label: &'static str,
    shortcut_hint: &'static str,
    key: &'static str,
    modifiers: &'static [&'static str],
    category: &'static str,
) -> MacroButtonSpec {
    MacroButtonSpec {
        id,
        label,
        shortcut_hint,
        key,
        modifiers,
        category,
    }
}

const CODE_BUTTONS: &[MacroButtonSpec] = &[
    spec(
        "palette",
        "Command Palette",
        "⌘⇧P",
        "p",
        &["cmd", "shift"],
        "navigate",
    ),
    spec("quick_open", "Open File", "⌘P", "p", &["cmd"], "navigate"),
    spec("terminal", "Toggle Terminal", "⌃`", "`", &["ctrl"], "panel"),
    spec("sidebar", "Toggle Sidebar", "⌘B", "b", &["cmd"], "panel"),
    spec(
        "search",
        "Find in Files",
        "⌘⇧F",
        "f",
        &["cmd", "shift"],
        "edit",
    ),
    spec("save", "Save All", "⌘⌥S", "s", &["cmd", "alt"], "edit"),
    spec("comment", "Toggle Comment", "⌘/", "/", &["cmd"], "edit"),
    spec("run", "Run / Debug", "F5", "f5", &[], "build"),
];

const BROWSER_BUTTONS: &[MacroButtonSpec] = &[
    spec("new_tab", "New Tab", "⌘T", "t", &["cmd"], "tabs"),
    spec("close_tab", "Close Tab", "⌘W", "w", &["cmd"], "tabs"),
    spec(
        "reopen",
        "Reopen Tab",
        "⌘⇧T",
        "t",
        &["cmd", "shift"],
        "tabs",
    ),
    spec("addr", "Address Bar", "⌘L", "l", &["cmd"], "navigate"),
    spec("back", "Go Back", "⌘[", "[", &["cmd"], "navigate"),
    spec("forward", "Go Forward", "⌘]", "]", &["cmd"], "navigate"),
    spec("reload", "Reload", "⌘R", "r", &["cmd"], "navigate"),
    spec("find", "Find on Page", "⌘F", "f", &["cmd"], "edit"),
];

const FIGMA_BUTTONS: &[MacroButtonSpec] = &[
    spec("move", "Move Tool", "V", "v", &[], "tool"),
    spec("frame", "Frame Tool", "F", "f", &[], "tool"),
    spec("pen", "Pen Tool", "P", "p", &[], "tool"),
    spec("text", "Text Tool", "T", "t", &[], "tool"),
    spec("fit", "Zoom to Fit", "⇧1", "1", &["shift"], "view"),
    spec("ui", "Toggle UI", "⌘\\", "\\", &["cmd"], "view"),
    spec("group", "Group Selection", "⌘G", "g", &["cmd"], "edit"),
    spec("undo", "Undo", "⌘Z", "z", &["cmd"], "edit"),
];

const PRESENTATION_BUTTONS: &[MacroButtonSpec] = &[
    spec("prev_slide", "Previous Slide", "←", "left", &[], "present"),
    spec("next_slide", "Next Slide", "→", "right", &[], "present"),
    spec(
        "play",
        "Start Slideshow",
        "⌘⌥P",
        "p",
        &["cmd", "alt"],
        "present",
    ),
    spec("black", "Black Screen", "B", "b", &[], "present"),
    spec("white", "White Screen", "W", "w", &[], "present"),
    spec("exit", "Exit Show", "Esc", "esc", &[], "present"),
];

const TERMINAL_BUTTONS: &[MacroButtonSpec] = &[
    spec("interrupt", "Stop Process", "⌃C", "c", &["ctrl"], "shell"),
    spec("clear", "Clear Screen", "⌘K", "k", &["cmd"], "shell"),
    spec("split", "New Tab", "⌘T", "t", &["cmd"], "window"),
    spec("close", "Close Tab", "⌘W", "w", &["cmd"], "window"),
    spec(
        "rev_search",
        "History Search",
        "⌃R",
        "r",
        &["ctrl"],
        "shell",
    ),
    spec("eof", "End Session", "⌃D", "d", &["ctrl"], "shell"),
];

const SYSTEM_BUTTONS: &[MacroButtonSpec] = &[
    spec(
        "spotlight",
        "Spotlight",
        "⌘Space",
        "space",
        &["cmd"],
        "system",
    ),
    spec(
        "mission",
        "Mission Control",
        "⌃↑",
        "up",
        &["ctrl"],
        "system",
    ),
    spec("switcher", "Switch App", "⌘Tab", "tab", &["cmd"], "system"),
    spec("copy", "Copy", "⌘C", "c", &["cmd"], "edit"),
    spec("paste", "Paste", "⌘V", "v", &["cmd"], "edit"),
    spec("undo", "Undo", "⌘Z", "z", &["cmd"], "edit"),
    spec(
        "screenshot",
        "Screenshot",
        "⌘⇧4",
        "4",
        &["cmd", "shift"],
        "system",
    ),
    spec(
        "lock",
        "Lock Screen",
        "⌃⌘Q",
        "q",
        &["ctrl", "cmd"],
        "system",
    ),
];

const APP_PRESETS: &[AppPreset] = &[
    AppPreset {
        keywords: &["code", "cursor", "zed"],
        buttons: CODE_BUTTONS,
    },
    AppPreset {
        keywords: &["safari", "chrome", "arc", "firefox"],
        buttons: BROWSER_BUTTONS,
    },
    AppPreset {
        keywords: &["figma"],
        buttons: FIGMA_BUTTONS,
    },
    AppPreset {
        keywords: &["keynote", "powerpoint"],
        buttons: PRESENTATION_BUTTONS,
    },
    AppPreset {
        keywords: &["terminal", "iterm", "warp"],
        buttons: TERMINAL_BUTTONS,
    },
];

/// Merges live Accessibility-scraped menu-bar items with SlateLink fallback presets.
pub fn deck_from_ax_items(app_name: &str, ax_items: Vec<MacroButton>) -> MacroDeck {
    if ax_items.is_empty() {
        return deck_for_app(app_name);
    }
    let mut buttons = ax_items;
    buttons.truncate(16);
    MacroDeck {
        app_name: if app_name.is_empty() {
            "macOS System".to_string()
        } else {
            app_name.to_string()
        },
        auto_generated: true,
        source: "ax_menu_bar".to_string(),
        buttons,
    }
}

/// Auto-generates a context-aware macro deck tailored to the frontmost macOS application.
pub fn deck_for_app(app_name: &str) -> MacroDeck {
    let lower = app_name.to_ascii_lowercase();
    let specs = APP_PRESETS
        .iter()
        .find(|preset| preset.keywords.iter().any(|kw| lower.contains(kw)))
        .map(|preset| preset.buttons)
        .unwrap_or(SYSTEM_BUTTONS);

    let resolved_name = if app_name.is_empty() {
        "macOS System".to_string()
    } else {
        app_name.to_string()
    };

    MacroDeck {
        app_name: resolved_name,
        auto_generated: true,
        source: "preset".to_string(),
        buttons: specs.iter().map(MacroButtonSpec::materialize).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_context_deck_for_known_and_default_apps() {
        let code = deck_for_app("Visual Studio Code");
        assert!(code.buttons.iter().any(|b| b.id == "palette"));
        let browser = deck_for_app("Safari");
        assert!(browser.buttons.iter().any(|b| b.id == "new_tab"));
        let fallback = deck_for_app("Preview");
        assert!(fallback.buttons.iter().any(|b| b.id == "spotlight"));
    }
}
