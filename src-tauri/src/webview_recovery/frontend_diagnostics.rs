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

fn is_path_stop_char(ch: char) -> bool {
    matches!(
        ch,
        '\r' | '\n' | '\t' | '"' | '\'' | ')' | ']' | '}' | ';' | ',' | '>' | '<' | '?' | '#' | '='
    )
}

fn is_simple_end_char(ch: char) -> bool {
    ch == '/' || ch == '\\' || ch.is_whitespace() || ch == ':' || is_path_stop_char(ch)
}

fn match_home_prefix_at(input: &str, pos: usize) -> Option<(usize, char)> {
    let rest = &input[pos..];
    if rest.starts_with("/home/") {
        return Some((6, '/'));
    }
    if rest.starts_with("/Users/") || rest.starts_with("/users/") {
        return Some((7, '/'));
    }
    let bytes = rest.as_bytes();
    if bytes.len() >= 9
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
        && bytes[3..8].eq_ignore_ascii_case(b"users")
        && matches!(bytes[8], b'/' | b'\\')
    {
        let sep = if bytes[2] == b'\\' || bytes[8] == b'\\' {
            '\\'
        } else {
            '/'
        };
        return Some((9, sep));
    }
    None
}

fn find_home_user_end(input: &str, after: usize) -> (usize, bool) {
    let rest = &input[after..];
    let mut has_non_space = false;
    let mut prev_is_space = false;
    let mut scanned_chars = 0usize;

    for (rel_idx, ch) in rest.char_indices() {
        if scanned_chars >= 96 {
            break;
        }
        scanned_chars += 1;
        if ch == '/' || ch == '\\' {
            if has_non_space && rel_idx > 0 && !prev_is_space {
                return (after + rel_idx, true);
            }
            break;
        }
        if ch == ':' || is_path_stop_char(ch) {
            break;
        }
        if !ch.is_whitespace() {
            has_non_space = true;
            prev_is_space = false;
        } else {
            prev_is_space = true;
        }
    }

    for (rel_idx, ch) in rest.char_indices() {
        if is_simple_end_char(ch) {
            return (after + rel_idx, ch == '/' || ch == '\\');
        }
    }
    (input.len(), false)
}

fn redact_user_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        if let Some((prefix_len, sep)) = match_home_prefix_at(input, cursor) {
            let after = cursor + prefix_len;
            let (end, consumed_sep) = find_home_user_end(input, after);
            if end == after {
                // Empty username segment: preserve prefix and advance cursor so later paths on the same line are still redacted.
                out.push_str(&input[cursor..after]);
                cursor = after;
                continue;
            }
            if consumed_sep {
                out.push_str(if sep == '\\' { "~\\" } else { "~/" });
                cursor = end + 1;
            } else {
                out.push('~');
                cursor = end;
            }
            continue;
        }
        let ch = input[cursor..].chars().next().unwrap();
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

fn redact_url_credentials(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input[cursor..].find("://") {
        let scheme_end = cursor + rel;
        let auth_start = scheme_end + 3;
        let rest = &input[auth_start..];
        let boundary = rest
            .find(|c: char| {
                c == '/'
                    || c == '\\'
                    || c.is_whitespace()
                    || matches!(c, '"' | '\'' | '<' | '>' | ')')
            })
            .unwrap_or(rest.len());
        let authority = &rest[..boundary];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str(&input[cursor..auth_start]);
            out.push_str("[redacted]@");
            cursor = auth_start + at_pos + 1;
        } else {
            out.push_str(&input[cursor..auth_start]);
            cursor = auth_start;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn is_sensitive_param_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "access_token"
            | "id_token"
            | "refresh_token"
            | "api_key"
            | "apikey"
            | "api-key"
            | "token"
            | "secret"
            | "password"
            | "passwd"
            | "pwd"
            | "auth"
            | "authorization"
            | "sig"
            | "signature"
            | "session"
            | "session_id"
            | "cookie"
            | "credential"
            | "private_key"
            | "jwt"
            | "bearer"
            | "key"
            | "code"
    )
}

fn redact_sensitive_query_params(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let bytes = input.as_bytes();
    while cursor < bytes.len() {
        let b = bytes[cursor];
        if matches!(b, b'?' | b'&' | b';') {
            out.push(b as char);
            cursor += 1;
            let key_start = cursor;
            while cursor < bytes.len()
                && !matches!(
                    bytes[cursor],
                    b'=' | b'&' | b'#' | b';' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\''
                )
            {
                cursor += 1;
            }
            let key = &input[key_start..cursor];
            out.push_str(key);
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                out.push('=');
                cursor += 1;
                let val_start = cursor;
                while cursor < bytes.len()
                    && !matches!(
                        bytes[cursor],
                        b'&' | b'#'
                            | b';'
                            | b' '
                            | b'\t'
                            | b'\r'
                            | b'\n'
                            | b'"'
                            | b'\''
                            | b')'
                            | b'>'
                            | b'<'
                    )
                {
                    cursor += 1;
                }
                if is_sensitive_param_name(key) {
                    out.push_str("[redacted]");
                } else {
                    out.push_str(&input[val_start..cursor]);
                }
            }
            continue;
        }
        let ch = input[cursor..].chars().next().unwrap();
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

fn match_header_prefix_at(input: &str, pos: usize) -> Option<&'static str> {
    if pos > 0 {
        let prev = input[..pos].chars().next_back().unwrap();
        if prev.is_ascii_alphanumeric() || prev == '-' || prev == '_' {
            return None;
        }
    }
    let rest = &input[pos..];
    for header in [
        "Proxy-Authorization",
        "Authorization",
        "Set-Cookie",
        "Cookie",
        "X-Api-Key",
    ] {
        if rest.len() > header.len()
            && rest.as_bytes()[..header.len()].eq_ignore_ascii_case(header.as_bytes())
        {
            let after_name = &rest[header.len()..];
            let trimmed = after_name.trim_start_matches([' ', '\t']);
            if trimmed.starts_with(':') {
                return Some(header);
            }
        }
    }
    None
}

fn match_bearer_or_basic_at(input: &str, pos: usize) -> Option<usize> {
    if pos > 0 {
        let prev = input[..pos].chars().next_back().unwrap();
        if prev.is_ascii_alphanumeric() || prev == '_' {
            return None;
        }
    }
    let rest = &input[pos..];
    for scheme in ["Bearer", "Basic"] {
        if rest.len() > scheme.len()
            && rest.as_bytes()[..scheme.len()].eq_ignore_ascii_case(scheme.as_bytes())
        {
            let after = &rest[scheme.len()..];
            if after.starts_with([' ', '\t']) {
                return Some(scheme.len());
            }
        }
    }
    None
}

fn redact_auth_headers_and_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        if let Some(header) = match_header_prefix_at(input, cursor) {
            let colon_rel = input[cursor + header.len()..].find(':').unwrap();
            let val_start = cursor + header.len() + colon_rel + 1;
            out.push_str(&input[cursor..val_start]);
            out.push_str(" [redacted]");
            let mut end = val_start;
            for (rel, ch) in input[val_start..].char_indices() {
                if matches!(ch, '\r' | '\n' | '"' | '\'' | ',' | ';') {
                    end = val_start + rel;
                    break;
                }
                end = val_start + rel + ch.len_utf8();
            }
            cursor = end;
            continue;
        }
        if let Some(scheme_len) = match_bearer_or_basic_at(input, cursor) {
            let after_scheme = cursor + scheme_len;
            let ws_len = input[after_scheme..]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
            let token_start = after_scheme + ws_len;
            let mut token_end = token_start;
            for (rel, ch) in input[token_start..].char_indices() {
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | ';' | ')' | '}' | ']') {
                    token_end = token_start + rel;
                    break;
                }
                token_end = token_start + rel + ch.len_utf8();
            }
            if token_end > token_start {
                out.push_str(&input[cursor..after_scheme]);
                out.push_str(" [redacted]");
                cursor = token_end;
                continue;
            }
        }
        let ch = input[cursor..].chars().next().unwrap();
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

pub(crate) fn redact_sensitive(input: &str) -> String {
    let step1 = redact_url_credentials(input);
    let step2 = redact_sensitive_query_params(&step1);
    let step3 = redact_auth_headers_and_tokens(&step2);
    redact_user_paths(&step3)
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
    let redacted = redact_sensitive(input);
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
    let redacted = redact_sensitive(input);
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
    fn redacts_after_empty_prefix_non_c_drives_spaces_cjk_file_urls_and_credentials() {
        let sample = concat!(
            "prefix /home/ then /home/SECRET_LINUX/src/main.ts ",
            "and /Users/ then /Users/张 三/work/doc.md ",
            "and D:\\Users\\Jane Doe\\file.txt ",
            "and e:/users/Mixed_User\\sub/a.js ",
            "and file:///D:/Users/FileUrlUser/app.ts ",
            "and https://admin:SUPER_SECRET_PASS@example.com/api?token=TOK_999&safe=ok ",
            "and Authorization: Bearer BEARER_SECRET_123"
        );
        let redacted = redact_sensitive(sample);
        for marker in [
            "SECRET_LINUX",
            "张 三",
            "Jane Doe",
            "Mixed_User",
            "FileUrlUser",
            "SUPER_SECRET_PASS",
            "admin:",
            "TOK_999",
            "BEARER_SECRET_123",
        ] {
            assert!(
                !redacted.contains(marker),
                "leaked marker {marker:?} in {redacted:?}"
            );
        }
        assert!(redacted.contains("~/src/main.ts"));
        assert!(redacted.contains("~/work/doc.md"));
        assert!(redacted.contains("~\\file.txt"));
        assert!(redacted.contains("safe=ok"));
        assert!(redacted.contains("https://[redacted]@example.com/api?token=[redacted]&safe=ok"));
    }

    #[test]
    fn redacts_before_utf8_truncation_and_survives_corrupt_log_dir() {
        let pad = "中".repeat(200);
        let msg = format!("{pad} /Users/SENSITIVE_USER_TAIL/app.ts");
        let sanitized = sanitize_single_line(&msg, MAX_MESSAGE_BYTES);
        assert!(!sanitized.contains("SENSITIVE_USER_TAIL"));
        assert!(sanitized.is_char_boundary(sanitized.len()));

        // A file standing where a directory is expected must return Err cleanly without panicking.
        let dir = tempfile::tempdir().expect("tempdir");
        let blocked = dir.path().join("not-a-dir");
        fs::write(&blocked, b"corrupt").expect("write");
        let record = FrontendErrorRecord {
            version: "0.6.5",
            window_label: "main",
            phase: "startup",
            name: "Error",
            message: "boot failed at /home/SENSITIVE_USER/x.ts",
            stack: "",
            component_stack: "",
            plugin_slug: None,
        };
        assert!(write_frontend_error_to_dir(&blocked, &record, MAX_LOG_BYTES).is_err());
    }

    #[test]
    fn rotates_two_generations_and_keeps_all_files_free_of_sensitive_markers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let record = FrontendErrorRecord {
            version: "0.6.5",
            window_label: "main",
            phase: "ui",
            name: "Error",
            message: "failed https://u:SECRET_PW@host/p?api_key=SECRET_KEY at D:\\Users\\SECRET_WIN\\a.ts",
            stack: "at /home/SECRET_LIN/src/App.tsx:12:3",
            component_stack: "",
            plugin_slug: None,
        };
        for _ in 0..4 {
            write_frontend_error_to_dir(dir.path(), &record, 80).expect("write");
        }
        for file_name in [LOG_FILE_NAME, LOG_ROTATE_1, LOG_ROTATE_2] {
            let content = fs::read_to_string(dir.path().join(file_name)).expect("read log");
            for marker in ["SECRET_PW", "SECRET_KEY", "SECRET_WIN", "SECRET_LIN"] {
                assert!(!content.contains(marker), "{file_name} leaked {marker}");
            }
            assert!(content.contains("~/src/App.tsx:12:3"));
        }
    }
}
