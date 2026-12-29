//! Target selection shared by paired phones and the bound private chat.
//! No path here may launch a browser or redirect a retired window ID.
use serde::{Deserialize, Serialize};

const RETIRED_BROWSER: &str = "mobile-remote-browser";

pub(super) fn retired_selector(selector: &str) -> bool {
    selector.eq_ignore_ascii_case(RETIRED_BROWSER)
        || selector.eq_ignore_ascii_case("tauri:mobile-remote-browser")
}

fn retired(w: &DesktopWindow) -> bool {
    retired_selector(&w.id) || w.kind == "tauri_browser"
}

/// A legacy Tauri host may also occur in OS enumeration. Match both title
/// and PID so a different application's same-titled window stays available.
pub(in crate::mobile::desktop) fn ordinary_windows(
    mut list: Vec<DesktopWindow>,
) -> Vec<DesktopWindow> {
    let excluded: Vec<_> = list
        .iter()
        .filter(|w| retired(w))
        .map(|w| (w.pid, w.title.clone()))
        .collect();
    list.retain(|w| {
        !retired(w)
            && !(w.id.starts_with("win:")
                && excluded
                    .iter()
                    .any(|(pid, title)| *pid == w.pid && *title == w.title))
    });
    list
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DesktopWindow {
    pub id: String,
    pub title: String,
    pub app_name: String,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
    pub focused: bool,
    pub kind: String,
}

/// Resolves an exact window ID, 1-based list index, numeric ID, or unique case-insensitive substring.
pub fn resolve_window<'a>(
    windows: &'a [DesktopWindow],
    selector: &str,
) -> Result<&'a DesktopWindow, String> {
    let trimmed = selector.trim();
    if trimmed.is_empty() || retired_selector(trimmed) {
        return Err("window_not_found".into());
    }
    let available = || windows.iter().filter(|item| !retired(item));
    if let Some(exact) = available().find(|w| w.id == trimmed) {
        return Ok(exact);
    }
    // A vanished explicit ID must not become a fuzzy match on an unrelated title.
    if trimmed.starts_with("tauri:") || trimmed.starts_with("win:") {
        return Err("window_not_found".into());
    }
    if let Ok(index) = trimmed.parse::<usize>() {
        if index >= 1 {
            if let Some(by_idx) = available().nth(index - 1) {
                return Ok(by_idx);
            }
        }
        let win_id = format!("win:{trimmed}");
        if let Some(by_win) = available().find(|w| w.id == win_id) {
            return Ok(by_win);
        }
    }
    let needle = trimmed.to_ascii_lowercase();
    let matches: Vec<&DesktopWindow> = available()
        .filter(|w| {
            w.title.to_ascii_lowercase().contains(&needle)
                || w.app_name.to_ascii_lowercase().contains(&needle)
                || w.id.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    if matches.len() == 1 {
        Ok(matches[0])
    } else if matches.is_empty() {
        Err("window_not_found".into())
    } else {
        Err("ambiguous_window_target".into())
    }
}
