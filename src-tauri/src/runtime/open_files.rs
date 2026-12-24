//! Keep OS requests until the main renderer has mounted and
//! restored Explorer tabs. Notifications only wake the consumer, never carry paths.
use std::{ffi::OsString, path::Path, sync::Mutex};

#[derive(Default)]
pub(crate) struct OpenFiles(Mutex<Vec<String>>);

fn local_url(url: url::Url) -> Option<String> {
    if url.scheme() != "file" || !matches!(url.host_str(), None | Some("localhost")) {
        return None;
    }
    let path = url
        .to_file_path()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()?;
    (!path.contains('\0')).then_some(path)
}

fn argument(value: OsString) -> Option<String> {
    let value = value.into_string().ok()?;
    if value.is_empty() || value.starts_with('-') {
        return None;
    }
    // Check absolute paths before URLs so a Windows drive isn't a scheme.
    let path = Path::new(&value);
    if path.is_absolute() {
        return Some(value);
    }
    if let Ok(url) = url::Url::parse(&value) {
        return local_url(url);
    }
    // Desktop launchers supply absolute paths. Also allow an existing relative
    // file from the command line, without interpreting arbitrary option values.
    if path.exists() {
        return std::path::absolute(path)
            .ok()?
            .into_os_string()
            .into_string()
            .ok();
    }
    None
}

impl OpenFiles {
    pub(crate) fn startup() -> Self {
        let paths = std::env::args_os().skip(1).filter_map(argument).collect();
        Self(Mutex::new(paths))
    }

    pub(crate) fn peek_pending(&self) -> Vec<String> {
        self.0.lock().map(|paths| paths.clone()).unwrap_or_default()
    }

    fn take(&self, label: &str) -> Result<Vec<String>, String> {
        if label != "main" {
            return Err("Only the main window can receive file requests".into());
        }
        let mut paths = self.0.lock().map_err(|e| e.to_string())?;
        Ok(std::mem::take(&mut *paths))
    }
}

#[tauri::command]
pub(crate) fn explorer_take_open_files(
    window: tauri::WebviewWindow,
    pending: tauri::State<'_, OpenFiles>,
) -> Result<Vec<String>, String> {
    pending.take(window.label())
}

pub(crate) fn deliver(app: &tauri::AppHandle, paths: Vec<String>) {
    use tauri::{Emitter, Manager};
    if paths.is_empty() {
        return;
    }
    let pending = app.state::<OpenFiles>();
    if let Ok(mut queue) = pending.0.lock() {
        queue.extend(paths);
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit_to("main", "explorer-open-files", ());
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn opened(app: &tauri::AppHandle, urls: &[url::Url]) {
    let paths: Vec<_> = urls.iter().cloned().filter_map(local_url).collect();
    deliver(app, paths);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_native_spelling_and_decodes_only_file_urls() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("目录 %20 #.md");
        let expected = path.to_str().unwrap();
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(
            argument(path.clone().into_os_string()).as_deref(),
            Some(expected)
        );
        assert_eq!(argument(url.as_str().into()).as_deref(), Some(expected));
        for value in [
            "",
            "--headless",
            "-psn_0_12345",
            "https://example.com/a",
            "file://host/share",
            "file:///a%00b",
        ] {
            assert_eq!(argument(value.into()), None, "{value}");
        }
    }

    #[test]
    fn only_main_can_drain_a_batch_and_a_later_batch_still_arrives() {
        let queue = OpenFiles(Mutex::new(vec!["one".into(), "two".into()]));
        assert!(queue.take("detached").is_err());
        assert_eq!(queue.take("main").unwrap(), ["one", "two"]);
        assert!(queue.take("main").unwrap().is_empty());
        queue.0.lock().unwrap().push("three".into());
        assert_eq!(queue.take("main").unwrap(), ["three"]);
    }
}
