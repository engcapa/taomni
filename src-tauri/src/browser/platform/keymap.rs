//! Pure browser shortcut mapping for the native keyboard adapter (design §3.3).
//!
//! The adapter is attached to a browser page's native `WebKitWebView` and only
//! runs while that page view has GTK focus. It intercepts the browser command
//! list below and emits `DriverEvent::Command`; Core forwards the command to
//! the owning window as `browser://command`.
//!
//! What is deliberately **not** intercepted (left to the page/input):
//! - platform editing chords: Ctrl+C/V/X/Z/A/Y/U, Shift+Insert, Ctrl+arrows,
//!   Home/End, IME composition keys, dead keys and AltGr (`Mod5`) input;
//! - `Esc`: address bar/find/menu Esc is handled by the trusted React chrome,
//!   while a focused page keeps Esc for page content (closing in-page modals,
//!   exiting fullscreen, cancelling IME). Therefore the driver never consumes
//!   Esc and never emits `browser.escape` from the page adapter; the command
//!   name remains reserved for chrome-initiated dispatch.
//! - `Ctrl+Shift+R` (hard reload), devtools chords and any chord with
//!   Super/Meta or AltGr.
//!
//! Chords (Linux/Windows, design §3.3 + contract §10.1):
//! | Chord | Command |
//! |---|---|
//! | Ctrl+L | `browser.location` |
//! | Ctrl+T / Ctrl+W / Ctrl+Shift+T | `browser.newTab` / `browser.close` / `browser.reopen` |
//! | Ctrl+Tab / Ctrl+Shift+Tab | `browser.next` / `browser.previous` |
//! | Alt+Left / Alt+Right | `browser.back` / `browser.forward` |
//! | Ctrl+R (and F5) | `browser.reload` |
//! | Ctrl+F / Ctrl+D / Ctrl+J | `browser.find` / `browser.bookmark` / `browser.downloads` |
//! | Ctrl++ or Ctrl+= / Ctrl+- / Ctrl+0 | `browser.zoomIn` / `browser.zoomOut` / `browser.zoomReset` |
//! | Ctrl+S | `browser.localSave` (Core/UI only acts on writable local HTML) |
//! | F6 / Shift+F6 | `browser.focusNext` / `browser.focusPrevious` |
//!
//! Key repeat and long press produce repeated press events; the adapter does
//! not add its own repeat suppression, so Core/shell command handling and
//! action request ids must stay idempotent (design §3.3).

/// Every command value allowed by contract §10.1. `browser.escape` is reserved
/// for trusted chrome dispatch (the page adapter leaves Esc to the page).
#[allow(dead_code)]
pub const BROWSER_COMMANDS: &[&str] = &[
    "browser.location",
    "browser.newTab",
    "browser.close",
    "browser.reopen",
    "browser.next",
    "browser.previous",
    "browser.back",
    "browser.forward",
    "browser.reload",
    "browser.find",
    "browser.bookmark",
    "browser.downloads",
    "browser.zoomIn",
    "browser.zoomOut",
    "browser.zoomReset",
    "browser.focusNext",
    "browser.focusPrevious",
    "browser.escape",
    "browser.localSave",
];

/// Normalized key press handed to the pure mapping.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyStroke {
    /// Canonical lowercase key: `a`–`z`, `0`–`9`, or a named key such as
    /// `tab`, `left`, `right`, `f5`, `f6`, `equal`, `plus`, `minus`, `kp_add`,
    /// `kp_subtract`, `kp_0`. Unknown/IME keys are left as `""`.
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    /// AltGr / X11 Mod5. Never interpreted as a shortcut modifier.
    pub altgr: bool,
}

impl KeyStroke {
    #[allow(dead_code)]
    pub fn new(key: &str, ctrl: bool, alt: bool, shift: bool) -> Self {
        Self {
            key: key.to_string(),
            ctrl,
            alt,
            shift,
            meta: false,
            altgr: false,
        }
    }
}

/// Map a normalized key stroke to a browser command, or `None` when the page
/// should receive the key unchanged.
pub fn command_for_stroke(stroke: &KeyStroke) -> Option<&'static str> {
    if stroke.altgr || stroke.meta {
        return None;
    }
    let key = stroke.key.as_str();
    if key.is_empty() {
        return None;
    }
    if stroke.alt {
        // Alt+Left/Right navigate back/forward; Ctrl+Alt, Shift+Alt and other
        // Alt chords belong to the page/IME.
        if stroke.ctrl || stroke.shift {
            return None;
        }
        return match key {
            "left" => Some("browser.back"),
            "right" => Some("browser.forward"),
            _ => None,
        };
    }
    if stroke.ctrl {
        if stroke.shift {
            return match key {
                "tab" => Some("browser.previous"),
                "t" => Some("browser.reopen"),
                // Ctrl+Shift+= produces '+' on most layouts; both Zoom In forms
                // are accepted, plus keypad '+'.
                "equal" | "plus" | "kp_add" => Some("browser.zoomIn"),
                _ => None,
            };
        }
        return match key {
            "tab" => Some("browser.next"),
            "l" => Some("browser.location"),
            "t" => Some("browser.newTab"),
            "w" => Some("browser.close"),
            "r" => Some("browser.reload"),
            "f" => Some("browser.find"),
            "d" => Some("browser.bookmark"),
            "j" => Some("browser.downloads"),
            "s" => Some("browser.localSave"),
            "equal" | "plus" | "kp_add" => Some("browser.zoomIn"),
            "minus" | "kp_subtract" => Some("browser.zoomOut"),
            "0" | "kp_0" => Some("browser.zoomReset"),
            _ => None,
        };
    }
    // No Control and no Alt: only the region-switch keys and F5 reload.
    match key {
        "f6" if stroke.shift => Some("browser.focusPrevious"),
        "f6" => Some("browser.focusNext"),
        "f5" if !stroke.shift => Some("browser.reload"),
        _ => None,
    }
}

/// Normalize a GDK keyval name (e.g. `ISO_Left_Tab`, `F6`, `KP_Add`) to the
/// canonical key used by [`command_for_stroke`]. Returns `None` for keys the
/// browser does not map; callers may then try the hardware-keycode fallback
/// for non-Latin layouts.
pub fn normalize_named_key(name: &str) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.len() == 1 {
        let ch = lower.chars().next()?;
        if ch.is_ascii_alphanumeric() {
            return Some(lower);
        }
    }
    let mapped = match lower.as_str() {
        "tab" | "iso_left_tab" => "tab",
        "return" | "kp_enter" => "return",
        "left" | "kp_left" => "left",
        "right" | "kp_right" => "right",
        "escape" => "escape",
        "equal" | "kp_equal" => "equal",
        "plus" | "kp_add" => "plus",
        "minus" | "kp_subtract" => "minus",
        "f5" => "f5",
        "f6" => "f6",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Normalize a printable keyval's Unicode character to the canonical key.
/// Only ASCII letters, digits and the three zoom punctuation keys are mapped;
/// anything else (including AltGr-produced characters and non-Latin letters)
/// yields `None` so it is never treated as a shortcut by itself.
pub fn normalize_char(ch: char) -> Option<String> {
    if ch.is_ascii_alphabetic() {
        return Some(ch.to_ascii_lowercase().to_string());
    }
    if ch.is_ascii_digit() {
        return Some(ch.to_string());
    }
    match ch {
        '+' => Some("plus".to_string()),
        '-' => Some("minus".to_string()),
        '=' => Some("equal".to_string()),
        _ => None,
    }
}

/// US-QWERTY X11 keycode fallback used only for Ctrl/Alt shortcuts on
/// non-Latin layouts (where the keyval has no ASCII mapping). GDK reports
/// X11-compatible keycodes on both X11 and Wayland. Physical-position mapping
/// is what browsers use so Ctrl+L/Ctrl+T keep working on a Cyrillic layout.
pub fn us_key_for_keycode(keycode: u16) -> Option<&'static str> {
    Some(match keycode {
        10 => "1",
        11 => "2",
        12 => "3",
        13 => "4",
        14 => "5",
        15 => "6",
        16 => "7",
        17 => "8",
        18 => "9",
        19 => "0",
        20 => "minus",
        21 => "equal",
        23 => "tab",
        24 => "q",
        25 => "w",
        26 => "e",
        27 => "r",
        28 => "t",
        29 => "y",
        30 => "u",
        31 => "i",
        32 => "o",
        33 => "p",
        38 => "a",
        39 => "s",
        40 => "d",
        41 => "f",
        42 => "g",
        43 => "h",
        44 => "j",
        45 => "k",
        46 => "l",
        52 => "z",
        53 => "x",
        54 => "c",
        55 => "v",
        56 => "b",
        57 => "n",
        58 => "m",
        72 => "f6",
        71 => "f5",
        113 => "left",
        114 => "right",
        82 => "kp_subtract",
        90 => "kp_0",
        86 => "kp_add",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<&'static str> {
        command_for_stroke(&KeyStroke::new(key, ctrl, alt, shift))
    }

    #[test]
    fn design_table_chords_map_to_contract_commands() {
        assert_eq!(cmd("l", true, false, false), Some("browser.location"));
        assert_eq!(cmd("t", true, false, false), Some("browser.newTab"));
        assert_eq!(cmd("w", true, false, false), Some("browser.close"));
        assert_eq!(cmd("t", true, false, true), Some("browser.reopen"));
        assert_eq!(cmd("tab", true, false, false), Some("browser.next"));
        assert_eq!(cmd("tab", true, false, true), Some("browser.previous"));
        assert_eq!(cmd("left", false, true, false), Some("browser.back"));
        assert_eq!(cmd("right", false, true, false), Some("browser.forward"));
        assert_eq!(cmd("r", true, false, false), Some("browser.reload"));
        assert_eq!(cmd("f", true, false, false), Some("browser.find"));
        assert_eq!(cmd("d", true, false, false), Some("browser.bookmark"));
        assert_eq!(cmd("j", true, false, false), Some("browser.downloads"));
        assert_eq!(cmd("equal", true, false, false), Some("browser.zoomIn"));
        assert_eq!(cmd("plus", true, false, true), Some("browser.zoomIn"));
        assert_eq!(cmd("kp_add", true, false, false), Some("browser.zoomIn"));
        assert_eq!(cmd("minus", true, false, false), Some("browser.zoomOut"));
        assert_eq!(
            cmd("kp_subtract", true, false, false),
            Some("browser.zoomOut")
        );
        assert_eq!(cmd("0", true, false, false), Some("browser.zoomReset"));
        assert_eq!(cmd("kp_0", true, false, false), Some("browser.zoomReset"));
        assert_eq!(cmd("s", true, false, false), Some("browser.localSave"));
        assert_eq!(cmd("f6", false, false, false), Some("browser.focusNext"));
        assert_eq!(cmd("f6", false, false, true), Some("browser.focusPrevious"));
        assert_eq!(cmd("f5", false, false, false), Some("browser.reload"));
    }

    #[test]
    fn editing_keys_ime_altgr_and_meta_are_not_intercepted() {
        for key in [
            "c",
            "v",
            "x",
            "z",
            "a",
            "y",
            "u",
            "insert",
            "backspace",
            "delete",
            "home",
            "end",
        ] {
            assert_eq!(cmd(key, true, false, false), None, "ctrl+{key}");
            assert_eq!(cmd(key, true, false, true), None, "ctrl+shift+{key}");
        }
        // Ctrl+arrows are word navigation inside editable fields.
        assert_eq!(cmd("left", true, false, false), None);
        assert_eq!(cmd("right", true, false, true), None);
        // AltGr input never becomes a shortcut, even for a letter key.
        let altgr = KeyStroke {
            key: "l".into(),
            ctrl: true,
            alt: false,
            shift: false,
            meta: false,
            altgr: true,
        };
        assert_eq!(command_for_stroke(&altgr), None);
        // Super/Meta chords belong to the desktop.
        let meta = KeyStroke {
            key: "t".into(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: true,
            altgr: false,
        };
        assert_eq!(command_for_stroke(&meta), None);
        // Plain typing and Escape are left to the page.
        for key in ["a", "l", "t", "w", "escape", "return", "space", ""] {
            assert_eq!(cmd(key, false, false, false), None, "plain {key}");
        }
        assert_eq!(cmd("escape", true, false, false), None);
        // Unmapped Ctrl+Shift combos pass through (devtools/page shortcuts).
        for key in ["c", "v", "f", "j", "d", "w", "l", "r", "s", "i"] {
            assert_eq!(cmd(key, true, false, true), None, "ctrl+shift+{key}");
        }
        // Alt+arrows with extra modifiers stay with the page.
        assert_eq!(cmd("left", false, true, true), None);
        assert_eq!(cmd("left", true, true, false), None);
    }

    #[test]
    fn every_mapped_command_is_in_the_contract_list() {
        let keys = [
            ("l", true, false, false),
            ("t", true, false, false),
            ("w", true, false, false),
            ("t", true, false, true),
            ("tab", true, false, false),
            ("tab", true, false, true),
            ("left", false, true, false),
            ("right", false, true, false),
            ("r", true, false, false),
            ("f", true, false, false),
            ("d", true, false, false),
            ("j", true, false, false),
            ("equal", true, false, false),
            ("minus", true, false, false),
            ("0", true, false, false),
            ("f6", false, false, false),
            ("f6", false, false, true),
            ("s", true, false, false),
            ("f5", false, false, false),
        ];
        for (key, ctrl, alt, shift) in keys {
            let command = cmd(key, ctrl, alt, shift).expect(key);
            assert!(
                BROWSER_COMMANDS.contains(&command),
                "{command} missing from contract list"
            );
        }
    }

    #[test]
    fn gdk_names_and_chars_normalize() {
        assert_eq!(normalize_named_key("ISO_Left_Tab").as_deref(), Some("tab"));
        assert_eq!(normalize_named_key("F6").as_deref(), Some("f6"));
        assert_eq!(normalize_named_key("KP_Add").as_deref(), Some("plus"));
        assert_eq!(normalize_named_key("Left").as_deref(), Some("left"));
        assert_eq!(normalize_named_key("Escape").as_deref(), Some("escape"));
        assert_eq!(normalize_named_key("Cyrillic_te"), None);
        assert_eq!(normalize_char('L').as_deref(), Some("l"));
        assert_eq!(normalize_char('7').as_deref(), Some("7"));
        assert_eq!(normalize_char('=').as_deref(), Some("equal"));
        assert_eq!(normalize_char('+').as_deref(), Some("plus"));
        assert_eq!(normalize_char('т'), None);
        assert_eq!(normalize_char('ł'), None);
    }

    #[test]
    fn latin_shortcuts_work_on_cyrillic_layout_via_hardware_keycode() {
        // Ctrl+т (physical L key) uses keycode 46 -> "l".
        let mapped = us_key_for_keycode(46).unwrap();
        assert_eq!(mapped, "l");
        assert_eq!(
            command_for_stroke(&KeyStroke::new(mapped, true, false, false)),
            Some("browser.location")
        );
        // Ctrl+Shift+т (physical T) -> reopen, not new tab.
        let t = us_key_for_keycode(28).unwrap();
        assert_eq!(
            command_for_stroke(&KeyStroke::new(t, true, false, true)),
            Some("browser.reopen")
        );
        // Unknown keycodes never map.
        assert_eq!(us_key_for_keycode(255), None);
    }
}
