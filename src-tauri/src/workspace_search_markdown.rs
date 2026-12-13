use super::{WorkspaceSearchState, is_markdown_path, validate_search_id};
use ignore::{Error as IgnoreError, WalkBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::UNIX_EPOCH;
use tauri::State;

pub(crate) const DEFAULT_MAX_DEPTH: usize = 24;
pub(crate) const DEFAULT_MAX_FILES: usize = 2_000;
pub(crate) const DEFAULT_MAX_FILE_BYTES: u64 = 1024 * 1024;
pub(crate) const DEFAULT_MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const HARD_MAX_DEPTH: usize = 64;
const HARD_MAX_FILES: usize = 10_000;
const HARD_MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const HARD_MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

const DEFAULT_SKIPPED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".gradle",
    ".idea",
    ".cache",
    "vendor",
];

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MarkdownIndexScanOptions {
    pub max_depth: Option<usize>,
    pub max_files: Option<usize>,
    pub max_file_bytes: Option<u64>,
    pub max_total_bytes: Option<u64>,
    /// Map of normalized forward-slash paths (or canonical keys) to `"mtime:size"` stamps.
    pub cached_stamps: HashMap<String, String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownIndexFileEntry {
    pub path: String,
    pub stamp: String,
    pub size: u64,
    pub content: Option<String>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownIndexScanResult {
    pub root: String,
    pub files: Vec<MarkdownIndexFileEntry>,
    pub unscanned_dirs: Vec<String>,
    pub partial: bool,
    pub truncated: bool,
    pub cancelled: bool,
}

fn normalized_display_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if let Some(rest) = raw.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else if let Some(rest) = raw.strip_prefix("//?/") {
        rest.to_string()
    } else {
        raw
    }
}

fn is_default_skipped_dir(name: &str) -> bool {
    DEFAULT_SKIPPED_DIRS
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

fn extract_ignore_error_path(err: &IgnoreError) -> Option<PathBuf> {
    match err {
        IgnoreError::Partial(errors) => errors.iter().find_map(extract_ignore_error_path),
        IgnoreError::WithPath { path, .. } => Some(path.clone()),
        IgnoreError::WithDepth { err, .. } => extract_ignore_error_path(err),
        IgnoreError::WithLineNumber { err, .. } => extract_ignore_error_path(err),
        IgnoreError::Loop { child, .. } => Some(child.clone()),
        _ => None,
    }
}

fn file_mtime_secs(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Result<(String, bool), String> {
    let mut file = File::open(path).map_err(|error| format!("Open {}: {error}", path.display()))?;
    let mut buffer = Vec::new();
    file.by_ref()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buffer)
        .map_err(|error| format!("Read {}: {error}", path.display()))?;
    let truncated = (buffer.len() as u64) > max_bytes;
    if truncated {
        buffer.truncate(max_bytes as usize);
        // Trim any trailing incomplete UTF-8 sequence after truncation.
        while !buffer.is_empty() && std::str::from_utf8(&buffer).is_err() {
            buffer.pop();
        }
    }
    let text = String::from_utf8_lossy(&buffer).into_owned();
    Ok((text, truncated))
}

pub(crate) fn scan_markdown_index_root(
    root: &str,
    options: &MarkdownIndexScanOptions,
    cancelled: &AtomicBool,
) -> Result<MarkdownIndexScanResult, String> {
    let max_depth = options
        .max_depth
        .unwrap_or(DEFAULT_MAX_DEPTH)
        .clamp(1, HARD_MAX_DEPTH);
    let max_files = options
        .max_files
        .unwrap_or(DEFAULT_MAX_FILES)
        .clamp(1, HARD_MAX_FILES);
    let max_file_bytes = options
        .max_file_bytes
        .unwrap_or(DEFAULT_MAX_FILE_BYTES)
        .clamp(1, HARD_MAX_FILE_BYTES);
    let max_total_bytes = options
        .max_total_bytes
        .unwrap_or(DEFAULT_MAX_TOTAL_BYTES)
        .clamp(1, HARD_MAX_TOTAL_BYTES);

    if cancelled.load(Ordering::Relaxed) {
        return Ok(MarkdownIndexScanResult {
            root: root.replace('\\', "/"),
            files: Vec::new(),
            unscanned_dirs: Vec::new(),
            partial: true,
            truncated: false,
            cancelled: true,
        });
    }

    let root_path = std::fs::canonicalize(root)
        .map_err(|error| format!("Resolve markdown root {root}: {error}"))?;
    if !root_path.is_dir() {
        return Err(format!("Markdown root is not a directory: {root}"));
    }
    let display_root = normalized_display_path(&root_path);

    let skipped_dirs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let skipped_for_filter = Arc::clone(&skipped_dirs);
    let hit_depth_limit = Arc::new(AtomicBool::new(false));
    let depth_for_filter = Arc::clone(&hit_depth_limit);
    let root_for_filter = root_path.clone();

    let mut walk = WalkBuilder::new(&root_path);
    walk.follow_links(false)
        .require_git(false)
        .max_depth(Some(max_depth + 1))
        .filter_entry(move |entry| {
            if entry.path() == root_for_filter {
                return true;
            }
            let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
            if is_dir {
                let name = entry.file_name().to_string_lossy();
                if is_default_skipped_dir(&name) {
                    if let Ok(mut list) = skipped_for_filter.lock() {
                        list.push(normalized_display_path(entry.path()));
                    }
                    return false;
                }
                if entry.depth() > max_depth {
                    depth_for_filter.store(true, Ordering::Relaxed);
                    if let Ok(mut list) = skipped_for_filter.lock() {
                        list.push(normalized_display_path(entry.path()));
                    }
                    return false;
                }
            }
            true
        });

    let mut files = Vec::new();
    let mut unscanned_dirs = Vec::new();
    let mut partial = false;
    let mut truncated = false;
    let mut total_bytes_read: u64 = 0;

    for entry in walk.build() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(MarkdownIndexScanResult {
                root: display_root,
                files: Vec::new(),
                unscanned_dirs: Vec::new(),
                partial: true,
                truncated,
                cancelled: true,
            });
        }
        let entry = match entry {
            Ok(item) => item,
            Err(err) => {
                partial = true;
                if let Some(err_path) = extract_ignore_error_path(&err) {
                    unscanned_dirs.push(normalized_display_path(&err_path));
                }
                continue;
            }
        };
        let Some(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() || !is_markdown_path(entry.path()) {
            continue;
        }
        if files.len() >= max_files {
            partial = true;
            truncated = true;
            break;
        }
        let path = entry.path();
        if !path.starts_with(&root_path) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => {
                partial = true;
                if let Some(parent) = path.parent() {
                    unscanned_dirs.push(normalized_display_path(parent));
                }
                continue;
            }
        };
        let size = metadata.len();
        let stamp = format!("{}:{size}", file_mtime_secs(&metadata));
        let display_path = normalized_display_path(path);
        let cache_hit = options
            .cached_stamps
            .get(&display_path)
            .or_else(|| options.cached_stamps.get(&display_path.to_lowercase()))
            .is_some_and(|cached| cached == &stamp);

        if cache_hit {
            files.push(MarkdownIndexFileEntry {
                path: display_path,
                stamp,
                size,
                content: None,
                truncated: false,
            });
            continue;
        }

        if size > max_file_bytes {
            partial = true;
            truncated = true;
            files.push(MarkdownIndexFileEntry {
                path: display_path,
                stamp: String::new(),
                size,
                content: None,
                truncated: true,
            });
            continue;
        }

        if total_bytes_read.saturating_add(size) > max_total_bytes {
            partial = true;
            truncated = true;
            files.push(MarkdownIndexFileEntry {
                path: display_path,
                stamp: String::new(),
                size,
                content: None,
                truncated: true,
            });
            continue;
        }

        match read_bounded_utf8(path, max_file_bytes) {
            Ok((content, file_truncated)) => {
                total_bytes_read = total_bytes_read.saturating_add(content.len() as u64);
                if file_truncated {
                    partial = true;
                    truncated = true;
                }
                files.push(MarkdownIndexFileEntry {
                    path: display_path,
                    stamp: if file_truncated { String::new() } else { stamp },
                    size,
                    content: Some(content),
                    truncated: file_truncated,
                });
            }
            Err(_) => {
                partial = true;
                if let Some(parent) = path.parent() {
                    unscanned_dirs.push(normalized_display_path(parent));
                }
            }
        }
    }

    if let Ok(mut skipped) = skipped_dirs.lock() {
        unscanned_dirs.append(&mut skipped);
    }
    if hit_depth_limit.load(Ordering::Relaxed) {
        partial = true;
        truncated = true;
    }
    unscanned_dirs.sort();
    unscanned_dirs.dedup();

    Ok(MarkdownIndexScanResult {
        root: display_root,
        files,
        unscanned_dirs,
        partial,
        truncated,
        cancelled: cancelled.load(Ordering::Relaxed),
    })
}

pub(crate) async fn workspace_markdown_index_scan_impl(
    state: State<'_, WorkspaceSearchState>,
    scan_id: String,
    root: String,
    options: Option<MarkdownIndexScanOptions>,
) -> Result<MarkdownIndexScanResult, String> {
    validate_search_id(&scan_id)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let searches = state.searches.clone();
    {
        let mut active = searches
            .lock()
            .map_err(|_| "Workspace search state is unavailable".to_string())?;
        if active.contains_key(&scan_id) {
            return Err("A scan with this id is already running".to_string());
        }
        active.insert(scan_id.clone(), cancel.clone());
    }
    let task_options = options.unwrap_or_default();
    let task_id = scan_id.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let outcome = scan_markdown_index_root(&root, &task_options, &cancel);
        if let Ok(mut active) = searches.lock() {
            active.remove(&task_id);
        }
        outcome
    })
    .await
    .map_err(|error| format!("Markdown index scan worker failed: {error}"))?;

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn scans_md_markdown_and_mdown_while_skipping_ignored_and_build_dirs() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "ignored_docs/\n").unwrap();
        fs::create_dir_all(dir.path().join("ignored_docs")).unwrap();
        fs::create_dir_all(dir.path().join("node_modules/pkg")).unwrap();
        fs::create_dir_all(dir.path().join("docs")).unwrap();
        fs::write(dir.path().join("a.md"), "alpha").unwrap();
        fs::write(dir.path().join("b.markdown"), "beta").unwrap();
        fs::write(dir.path().join("docs/c.mdown"), "gamma").unwrap();
        fs::write(dir.path().join("docs/d.txt"), "not markdown").unwrap();
        fs::write(dir.path().join("ignored_docs/skip.md"), "ignored").unwrap();
        fs::write(dir.path().join("node_modules/pkg/readme.md"), "dep").unwrap();

        let result = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions::default(),
            &AtomicBool::new(false),
        )
        .unwrap();

        assert!(!result.cancelled);
        assert!(!result.truncated);
        let mut names: Vec<String> = result
            .files
            .iter()
            .map(|item| {
                Path::new(&item.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(names, vec!["a.md", "b.markdown", "c.mdown"]);
        assert!(
            result
                .unscanned_dirs
                .iter()
                .any(|entry| entry.ends_with("/node_modules")),
            "expected node_modules in unscanned_dirs: {:?}",
            result.unscanned_dirs
        );
    }

    #[test]
    fn reuses_cached_stamps_without_returning_content() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.md"), "hello").unwrap();

        let first = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(first.files.len(), 1);
        assert_eq!(first.files[0].content.as_deref(), Some("hello"));

        let mut cached = HashMap::new();
        cached.insert(first.files[0].path.clone(), first.files[0].stamp.clone());
        let second = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions {
                cached_stamps: cached,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(second.files.len(), 1);
        assert_eq!(second.files[0].content, None);
    }

    #[test]
    fn enforces_file_count_depth_and_byte_limits_and_cancellation() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("l1/l2/l3")).unwrap();
        fs::write(dir.path().join("a.md"), "1234567890").unwrap();
        fs::write(dir.path().join("b.md"), "small").unwrap();
        fs::write(dir.path().join("l1/l2/l3/deep.md"), "deep").unwrap();

        let limited = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions {
                max_depth: Some(1),
                max_file_bytes: Some(6),
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(limited.partial);
        assert!(limited.truncated);
        assert!(
            !limited
                .files
                .iter()
                .any(|item| item.path.ends_with("deep.md"))
        );
        let big = limited
            .files
            .iter()
            .find(|item| item.path.ends_with("a.md"))
            .unwrap();
        assert!(big.truncated);
        assert!(big.content.is_none());

        let count_limited = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions {
                max_files: Some(1),
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(count_limited.files.len(), 1);
        assert!(count_limited.partial);
        assert!(count_limited.truncated);

        let cancelled = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions::default(),
            &AtomicBool::new(true),
        )
        .unwrap();
        assert!(cancelled.cancelled);
        assert!(cancelled.files.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlink_loops_and_unreadable_directories_without_aborting() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempdir().unwrap();
        fs::write(dir.path().join("ok.md"), "visible").unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("secret.md"), "hidden").unwrap();
        symlink(dir.path(), dir.path().join("loop_link")).unwrap();

        let mut perms = fs::metadata(&locked).unwrap().permissions();
        perms.set_mode(0o000);
        fs::set_permissions(&locked, perms).unwrap();

        let result = scan_markdown_index_root(
            &dir.path().to_string_lossy(),
            &MarkdownIndexScanOptions::default(),
            &AtomicBool::new(false),
        );

        let mut restore = fs::metadata(&locked).unwrap().permissions();
        restore.set_mode(0o755);
        let _ = fs::set_permissions(&locked, restore);

        let result = result.unwrap();
        assert!(result.files.iter().any(|item| item.path.ends_with("ok.md")));
        // Running as root ignores 0o000 permissions, so only assert unreadable recording when non-root.
        if unsafe { libc::geteuid() } != 0 {
            assert!(result.partial);
            assert!(
                result
                    .unscanned_dirs
                    .iter()
                    .any(|entry| entry.ends_with("/locked")),
                "expected locked dir in unscanned_dirs: {:?}",
                result.unscanned_dirs
            );
        }
    }
}
