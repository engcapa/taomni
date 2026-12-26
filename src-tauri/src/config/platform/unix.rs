use super::paths::initial_dir_from;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const CLIPBOARD_READER_TIMEOUT: Duration = Duration::from_secs(2);
const CLIPBOARD_READER_POLL_INTERVAL: Duration = Duration::from_millis(10);

#[cfg(target_os = "linux")]
#[path = "unix_file_clipboard.rs"]
mod file_clipboard;
#[cfg(target_os = "linux")]
pub use file_clipboard::{
    clipboard_read_files, clipboard_update_cut_files, clipboard_write_files,
    clipboard_write_files_with_cut,
};

pub fn select_private_key_file(current_path: Option<&str>) -> Result<Option<String>, String> {
    let initial = initial_dir_from(current_path);
    open_file_dialog("Select private key", initial.as_deref())
}

pub fn select_upload_file() -> Result<Vec<String>, String> {
    open_file_dialog_multi("Select files to send", dirs::home_dir().as_deref())
}

pub fn select_save_directory(_current_path: Option<&str>) -> Result<Option<String>, String> {
    let initial = dirs::download_dir().or_else(dirs::home_dir);
    open_dir_dialog("Select save directory", initial.as_deref())
}

pub fn select_folder_path(current_path: Option<&str>) -> Result<Option<String>, String> {
    let initial = initial_dir_from(current_path).or_else(dirs::home_dir);
    open_dir_dialog("Select folder to open", initial.as_deref())
}

pub fn select_file_path(current_path: Option<&str>) -> Result<Option<String>, String> {
    let initial = initial_dir_from(current_path);
    open_file_dialog("Select file to open", initial.as_deref())
}

pub fn select_save_file_path(
    default_name: Option<&str>,
    current_path: Option<&str>,
) -> Result<Option<String>, String> {
    let initial_dir = initial_dir_from(current_path)
        .or_else(dirs::download_dir)
        .or_else(dirs::home_dir);
    let initial_path = initial_dir.map(|dir| {
        let mut path = dir;
        if let Some(name) = default_name {
            path.push(name);
        }
        path
    });
    open_save_dialog("Save as", initial_path.as_deref())
}

/// Best-effort text fallback for environments where arboard cannot answer
/// an X11 selection request (or where only a Wayland helper is available).
/// A missing owner is reported as `None`, allowing the WebKit clipboard
/// API or the caller's normal empty-clipboard handling to decide next.
pub fn clipboard_read_text_fallback() -> Result<Option<String>, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(text) = run_clipboard_reader("wl-paste", &["--no-newline"])? {
            return Ok(Some(text));
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        if let Ok(Some(text)) = run_clipboard_reader("xclip", &["-selection", "clipboard", "-o"]) {
            return Ok(Some(text));
        }
        if let Ok(Some(text)) = run_clipboard_reader("xsel", &["--clipboard", "--output"]) {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

/// `wl-copy` exits after handing ownership to the compositor. X11 owners
/// are deliberately not spawned here: a synchronous xclip/xsel fallback
/// would either block forever or lose ownership as soon as the helper is
/// killed. arboard remains the authoritative X11 writer.
pub fn clipboard_write_text_fallback(text: &str) -> Result<(), String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("no Wayland clipboard helper available".into());
    }
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("wl-copy: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        std::io::Write::write_all(&mut stdin, text.as_bytes())
            .map_err(|e| format!("wl-copy stdin: {}", e))?;
    }
    let status = child.wait().map_err(|e| format!("wl-copy: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {}", status))
    }
}

fn open_file_dialog_multi(title: &str, initial_dir: Option<&Path>) -> Result<Vec<String>, String> {
    match run_zenity_multi(title, initial_dir) {
        Ok(result) => return result,
        Err(DialogAttempt::NotFound) => {}
        Err(DialogAttempt::Failed(err)) => return Err(err),
    }

    match run_kdialog_multi(title, initial_dir) {
        Ok(result) => result,
        Err(DialogAttempt::NotFound) => {
            Err("No native file dialog helper found. Install zenity or kdialog.".to_string())
        }
        Err(DialogAttempt::Failed(err)) => Err(err),
    }
}

fn run_zenity_multi(
    title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Vec<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("zenity");
    cmd.arg("--file-selection")
        .arg("--multiple")
        .arg("--separator=\n")
        .arg(format!("--title={}", title));
    if let Some(dir) = initial_dir {
        cmd.arg(format!("--filename={}", dir_with_separator(dir)));
    }
    handle_output_multi(cmd.output(), "zenity")
}

fn run_kdialog_multi(
    _title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Vec<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("kdialog");
    cmd.arg("--getopenfilenames")
        .arg(initial_dir.unwrap_or_else(|| Path::new("~")));
    handle_output_multi(cmd.output(), "kdialog")
}

fn handle_output_multi(
    result: std::io::Result<Output>,
    helper: &str,
) -> Result<Result<Vec<String>, String>, DialogAttempt> {
    match result {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(DialogAttempt::NotFound),
        Err(err) => Err(DialogAttempt::Failed(format!("{helper}: {err}"))),
        Ok(output) if output.status.success() => {
            let paths: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Ok(Ok(paths))
        }
        Ok(output) if output.status.code() == Some(1) => Ok(Ok(vec![])),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(DialogAttempt::Failed(format!(
                "{helper}: {}",
                stderr.trim()
            )))
        }
    }
}

fn open_file_dialog(title: &str, initial_dir: Option<&Path>) -> Result<Option<String>, String> {
    match run_zenity(title, initial_dir) {
        Ok(result) => return result,
        Err(DialogAttempt::NotFound) => {}
        Err(DialogAttempt::Failed(err)) => return Err(err),
    }

    match run_kdialog(title, initial_dir) {
        Ok(result) => result,
        Err(DialogAttempt::NotFound) => {
            Err("No native file dialog helper found. Install zenity or kdialog.".to_string())
        }
        Err(DialogAttempt::Failed(err)) => Err(err),
    }
}

enum DialogAttempt {
    NotFound,
    Failed(String),
}

fn run_zenity(
    title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("zenity");
    cmd.arg("--file-selection")
        .arg(format!("--title={}", title));
    if let Some(dir) = initial_dir {
        cmd.arg(format!("--filename={}", dir_with_separator(dir)));
    }
    handle_output(cmd.output(), "zenity")
}

fn run_kdialog(
    _title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("kdialog");
    cmd.arg("--getopenfilename")
        .arg(initial_dir.unwrap_or_else(|| Path::new("~")));
    handle_output(cmd.output(), "kdialog")
}

fn handle_output(
    result: std::io::Result<Output>,
    helper: &str,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    match result {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(DialogAttempt::NotFound),
        Err(err) => Err(DialogAttempt::Failed(format!("{helper}: {err}"))),
        Ok(output) if output.status.success() => {
            let path = String::from_utf8_lossy(&output.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string();
            Ok(Ok((!path.is_empty()).then_some(path)))
        }
        Ok(output) if output.status.code() == Some(1) => Ok(Ok(None)),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(DialogAttempt::Failed(format!(
                "{helper}: {}",
                stderr.trim()
            )))
        }
    }
}

fn dir_with_separator(path: &Path) -> String {
    let mut value = path.to_string_lossy().into_owned();
    if !value.ends_with(std::path::MAIN_SEPARATOR) {
        value.push(std::path::MAIN_SEPARATOR);
    }
    value
}

fn open_dir_dialog(title: &str, initial_dir: Option<&Path>) -> Result<Option<String>, String> {
    match run_zenity_dir(title, initial_dir) {
        Ok(result) => return result,
        Err(DialogAttempt::NotFound) => {}
        Err(DialogAttempt::Failed(err)) => return Err(err),
    }

    match run_kdialog_dir(title, initial_dir) {
        Ok(result) => result,
        Err(DialogAttempt::NotFound) => {
            Err("No native file dialog helper found. Install zenity or kdialog.".to_string())
        }
        Err(DialogAttempt::Failed(err)) => Err(err),
    }
}

fn run_zenity_dir(
    title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("zenity");
    cmd.arg("--file-selection")
        .arg("--directory")
        .arg(format!("--title={}", title));
    if let Some(dir) = initial_dir {
        cmd.arg(format!("--filename={}", dir_with_separator(dir)));
    }
    handle_output(cmd.output(), "zenity")
}

fn run_kdialog_dir(
    _title: &str,
    initial_dir: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("kdialog");
    cmd.arg("--getexistingdirectory")
        .arg(initial_dir.unwrap_or_else(|| Path::new("~")));
    handle_output(cmd.output(), "kdialog")
}

fn open_save_dialog(title: &str, initial_path: Option<&Path>) -> Result<Option<String>, String> {
    match run_zenity_save(title, initial_path) {
        Ok(result) => return result,
        Err(DialogAttempt::NotFound) => {}
        Err(DialogAttempt::Failed(err)) => return Err(err),
    }

    match run_kdialog_save(title, initial_path) {
        Ok(result) => result,
        Err(DialogAttempt::NotFound) => {
            Err("No native file dialog helper found. Install zenity or kdialog.".to_string())
        }
        Err(DialogAttempt::Failed(err)) => Err(err),
    }
}

fn run_zenity_save(
    title: &str,
    initial_path: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("zenity");
    cmd.arg("--file-selection")
        .arg("--save")
        .arg("--confirm-overwrite")
        .arg(format!("--title={}", title));
    if let Some(path) = initial_path {
        cmd.arg(format!("--filename={}", path.to_string_lossy()));
    }
    handle_output(cmd.output(), "zenity")
}

fn run_kdialog_save(
    _title: &str,
    initial_path: Option<&Path>,
) -> Result<Result<Option<String>, String>, DialogAttempt> {
    let mut cmd = Command::new("kdialog");
    cmd.arg("--getsavefilename")
        .arg(initial_path.unwrap_or_else(|| Path::new("~")));
    handle_output(cmd.output(), "kdialog")
}

#[cfg(not(target_os = "linux"))]
pub fn clipboard_read_files() -> Result<Vec<String>, String> {
    Err(super::clipboard::file_clipboard::error(
        "unsupported",
        "native file clipboard is not supported on this Unix platform",
    ))
}

fn run_clipboard_reader(program: &str, args: &[&str]) -> Result<Option<String>, String> {
    run_clipboard_reader_with_timeout(program, args, CLIPBOARD_READER_TIMEOUT)
}

fn run_clipboard_reader_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<Option<String>, String> {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{program}: {err}")),
        Ok(child) => child,
    };

    let stdout_reader = child.stdout.take().map(|mut stdout| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            stdout.read_to_end(&mut buf).map(|_| buf)
        })
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    tracing::warn!(
                        program,
                        timeout_ms = timeout.as_millis() as u64,
                        "clipboard reader timed out; killed hung helper"
                    );
                    break None;
                }
                std::thread::sleep(CLIPBOARD_READER_POLL_INTERVAL);
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(handle) = stdout_reader {
                    let _ = handle.join();
                }
                return Err(format!("{program}: {err}"));
            }
        }
    };

    let stdout = match stdout_reader {
        Some(handle) => match handle.join() {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(err)) => {
                if status.is_some() {
                    return Err(format!("{program} stdout: {err}"));
                }
                Vec::new()
            }
            Err(_) => return Err(format!("{program}: stdout reader thread panicked")),
        },
        None => Vec::new(),
    };

    match status {
        Some(status) if status.success() => super::clipboard_text::decode_payload(program, stdout),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod clipboard_reader_tests {
    use super::run_clipboard_reader_with_timeout;
    use std::time::{Duration, Instant};

    #[test]
    fn returns_stdout_payload_before_timeout() {
        let result = run_clipboard_reader_with_timeout(
            "sh",
            &["-c", "printf 'taomni-clip-ok'"],
            Duration::from_secs(2),
        );
        assert_eq!(result, Ok(Some("taomni-clip-ok".to_string())));
    }

    #[test]
    fn drains_payload_larger_than_os_pipe_buffer() {
        let result = run_clipboard_reader_with_timeout(
            "sh",
            &["-c", "head -c 131072 /dev/zero | tr '\\0' 'a'"],
            Duration::from_secs(5),
        )
        .expect("large payload should not error");
        let text = result.expect("large payload should be present");
        assert_eq!(text.len(), 131_072);
        assert!(text.bytes().all(|b| b == b'a'));
    }

    #[test]
    fn kills_hung_helper_when_timeout_elapses() {
        let started = Instant::now();
        let result =
            run_clipboard_reader_with_timeout("sleep", &["30"], Duration::from_millis(150));
        let elapsed = started.elapsed();
        assert_eq!(result, Ok(None));
        assert!(
            elapsed < Duration::from_secs(2),
            "hung helper was not terminated promptly: {elapsed:?}"
        );
    }

    #[test]
    fn returns_none_for_missing_binary_and_nonzero_exit() {
        assert_eq!(
            run_clipboard_reader_with_timeout(
                "taomni-nonexistent-clipboard-helper-xyz",
                &[],
                Duration::from_secs(1),
            ),
            Ok(None)
        );
        assert_eq!(
            run_clipboard_reader_with_timeout("sh", &["-c", "exit 1"], Duration::from_secs(1)),
            Ok(None)
        );
    }
}

#[cfg(not(target_os = "linux"))]
pub fn clipboard_write_files(_paths: &[String]) -> Result<(), String> {
    Err(super::clipboard::file_clipboard::error(
        "unsupported",
        "native file clipboard is not supported on this Unix platform",
    ))
}
