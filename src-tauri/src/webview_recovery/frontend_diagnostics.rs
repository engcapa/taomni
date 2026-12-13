//! Bounded release diagnostic log (`frontend-errors.log`) for React error
//! boundaries, startup failures, plugin render boundaries, and uncaught JS
//! errors / promise rejections.

use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, WebviewWindow};

const LOG_FILE_NAME: &str = "frontend-errors.log";
const LOG_ROTATE_1: &str = "frontend-errors.1.log";
const LOG_ROTATE_2: &str = "frontend-errors.2.log";
const MAX_LOG_BYTES: u64 = 256 * 1024;
const MAX_NAME_BYTES: usize = 128;
const MAX_MESSAGE_BYTES: usize = 512;
const MAX_STACK_BYTES: usize = 2048;
const MAX_SLUG_BYTES: usize = 64;

static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub(crate) struct FrontendErrorRecord<'a> {
    pub version: &'a str,
    pub window_label: &'a str,
    pub phase: &'a str,
    pub name: &'a str,
    pub message: &'a str,
    pub stack: &'a str,
    pub component_stack: &'a str,
    pub plugin_slug: Option<&'a str>,
}

#[tauri::command]
pub fn frontend_error_report(
    app: AppHandle,
    window: WebviewWindow,
    phase: String,
    name: String,
    message: String,
    stack: Option<String>,
    component_stack: Option<String>,
    plugin_slug: Option<String>,
) -> Result<(), String> {
    let Ok(dir) = app.path().app_log_dir() else {
        return Ok(());
    };
    let version = app.package_info().version.to_string();
    let record = FrontendErrorRecord {
        version: &version,
        window_label: window.label(),
        phase: &phase,
        name: &name,
        message: &message,
        stack: stack.as_deref().unwrap_or(""),
        component_stack: component_stack.as_deref().unwrap_or(""),
        plugin_slug: plugin_slug.as_deref(),
    };
    let _ = write_frontend_error_to_dir(&dir, &record, MAX_LOG_BYTES);
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn sanitize_phase(phase: &str) -> &'static str {
    match phase {
        "startup" => "startup",
        "ui" => "ui",
        "plugin" => "plugin",
        "window" => "window",
        "promise" => "promise",
        _ => "unknown",
    }
}

fn sanitize_slug(slug: Option<&str>) -> String {
    let Some(raw) = slug else {
        return "-".to_owned();
    };
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(MAX_SLUG_BYTES)
        .collect();
    if cleaned.is_empty() {
        "-".to_owned()
    } else {
        cleaned
    }
}

fn redact_user_paths(input: &str) -> String {
    let mut out = input.to_owned();
    for prefix in ["/home/", "/Users/", "C:\\Users\\", "c:\\Users\\"] {
        while let Some(pos) = out.find(prefix) {
            let after = pos + prefix.len();
            let sep = if prefix.contains('\\') { '\\' } else { '/' };
            let rest = &out[after..];
            let end = rest
                .find(|c: char| {
                    c == sep || c.is_whitespace() || matches!(c, ':' | ')' | '"' | '\'')
                })
                .unwrap_or(rest.len());
            if end == 0 {
                break;
            }
            let replacement = if sep == '\\' { "~\\" } else { "~/" };
            let replace_end = if rest.as_bytes().get(end) == Some(&(sep as u8)) {
                after + end + 1
            } else {
                after + end
            };
            out.replace_range(pos..replace_end, replacement);
        }
    }
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &input[..end])
}

fn sanitize_single_line(input: &str, max_bytes: usize) -> String {
    let redacted = redact_user_paths(input);
    let mut collapsed = String::with_capacity(redacted.len().min(max_bytes + 4));
    for ch in redacted.chars() {
        if matches!(ch, '\r' | '\n' | '\t') {
            collapsed.push(' ');
        } else if !ch.is_control() {
            collapsed.push(ch);
        }
    }
    truncate_utf8(collapsed.trim(), max_bytes)
}

fn sanitize_escaped_multiline(input: &str, max_bytes: usize) -> String {
    let redacted = redact_user_paths(input);
    let mut escaped = String::with_capacity(redacted.len().min(max_bytes + 4));
    for ch in redacted.chars() {
        match ch {
            '\n' => escaped.push_str("\\n"),
            '\r' => {}
            '\t' => escaped.push(' '),
            c if c.is_control() => {}
            c => escaped.push(c),
        }
    }
    truncate_utf8(escaped.trim(), max_bytes)
}

fn format_entry(record: &FrontendErrorRecord<'_>, timestamp_ms: u64) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    record.window_label.hash(&mut hasher);
    let phase = sanitize_phase(record.phase);
    let slug = sanitize_slug(record.plugin_slug);
    let name = sanitize_single_line(record.name, MAX_NAME_BYTES);
    let message = sanitize_single_line(record.message, MAX_MESSAGE_BYTES);
    let stack = sanitize_escaped_multiline(record.stack, MAX_STACK_BYTES);
    let component_stack = sanitize_escaped_multiline(record.component_stack, MAX_STACK_BYTES);

    let mut line = format!(
        "{timestamp_ms} version={} window={:x} phase={phase} plugin={slug} name={name:?} message={message:?}",
        record.version,
        hasher.finish()
    );
    if !stack.is_empty() {
        line.push_str(&format!(" stack={stack:?}"));
    }
    if !component_stack.is_empty() {
        line.push_str(&format!(" component_stack={component_stack:?}"));
    }
    line
}

pub(crate) fn write_frontend_error_to_dir(
    dir: &Path,
    record: &FrontendErrorRecord<'_>,
    max_bytes: u64,
) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(dir)?;
    let path = dir.join(LOG_FILE_NAME);
    if fs::metadata(&path).is_ok_and(|m| m.len() >= max_bytes) {
        let _ = fs::remove_file(dir.join(LOG_ROTATE_2));
        let _ = fs::rename(dir.join(LOG_ROTATE_1), dir.join(LOG_ROTATE_2));
        let _ = fs::rename(&path, dir.join(LOG_ROTATE_1));
    }
    let line = format_entry(record, now_ms());
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_control_chars_redacts_home_paths_and_bounds_lengths() {
        let long_msg = "x".repeat(1000);
        let record = FrontendErrorRecord {
            version: "0.6.5",
            window_label: "sftp-secret-session-42",
            phase: "plugin",
            name: "TypeError\nInjected",
            message: &long_msg,
            stack: "Error: boom\n    at /home/alice/project/src/App.tsx:10:5\n    at C:\\Users\\bob\\app.js:1",
            component_stack: "\n  at Pane\n  at Root",
            plugin_slug: Some("taoffice-word;rm -rf"),
        };
        let line = format_entry(&record, 1234567890);
        assert!(!line.contains('\n'));
        assert!(!line.contains("sftp-secret-session-42"));
        assert!(!line.contains("/home/alice/"));
        assert!(!line.contains("C:\\Users\\bob\\"));
        assert!(line.contains("~/project/src/App.tsx:10:5"));
        assert!(line.contains(r"~\\app.js:1"));
        assert!(line.contains("phase=plugin"));
        assert!(line.contains("plugin=taoffice-wordrm-rf"));
        assert!(line.contains("..."));
    }

    #[test]
    fn rotates_two_generations_when_log_exceeds_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let record = FrontendErrorRecord {
            version: "0.6.5",
            window_label: "main",
            phase: "ui",
            name: "Error",
            message: "test rotation payload",
            stack: "",
            component_stack: "",
            plugin_slug: None,
        };
        for _ in 0..4 {
            write_frontend_error_to_dir(dir.path(), &record, 80).expect("write");
        }
        assert!(dir.path().join(LOG_FILE_NAME).exists());
        assert!(dir.path().join(LOG_ROTATE_1).exists());
        assert!(dir.path().join(LOG_ROTATE_2).exists());
    }
}
