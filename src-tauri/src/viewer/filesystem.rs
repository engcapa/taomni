use super::paths::{absolute, display, io_error};
use super::{BytesData, FileStat, HARD_BYTES};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(super) fn mtime(metadata: &fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(super) fn limit(requested: Option<u64>, default: u64, hard: u64) -> Result<u64, String> {
    let limit = requested.unwrap_or(default);
    if limit == 0 || limit > hard {
        return Err(format!(
            "too_large: Read budget must be between 1 and {hard} bytes"
        ));
    }
    Ok(limit)
}

pub(crate) fn open_regular(path: &str) -> Result<(PathBuf, File, fs::Metadata), String> {
    let path = absolute(path)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options
        .open(&path)
        .map_err(|error| io_error("open file", error))?;
    let metadata = file
        .metadata()
        .map_err(|error| io_error("stat file", error))?;
    if !metadata.is_file() {
        return Err("permission: Viewer can only read regular files".into());
    }
    Ok((path, file, metadata))
}

/// The extra byte detects growth/truncation without unbounded fs::read.
pub(crate) fn bounded_read(file: &mut File, limit: u64) -> Result<Vec<u8>, String> {
    let size = file
        .metadata()
        .map_err(|error| io_error("stat file", error))?
        .len();
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size.min(limit).saturating_add(1) as usize)
        .map_err(|_| "too_large: Insufficient memory for this file")?;
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error("read file", error))?;
    Ok(bytes)
}

pub(crate) fn mime(path: &Path, sample: &[u8]) -> String {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let known = match extension.as_str() {
        "htm" | "html" => Some("text/html"),
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "tif" | "tiff" => Some("image/tiff"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "css" => Some("text/css"),
        "js" | "mjs" => Some("text/javascript"),
        "json" | "map" => Some("application/json"),
        "woff" => Some("font/woff"),
        "woff2" => Some("font/woff2"),
        "ttf" => Some("font/ttf"),
        "otf" => Some("font/otf"),
        "xml" => Some("application/xml"),
        "txt" | "log" | "ini" | "conf" | "env" | "yaml" | "yml" | "toml" => Some("text/plain"),
        "md" | "markdown" | "mdown" => Some("text/markdown"),
        "csv" => Some("text/csv"),
        "pdf" => Some("application/pdf"),
        "wasm" => Some("application/wasm"),
        _ => None,
    };
    known.map(str::to_string).unwrap_or_else(|| {
        tauri::utils::mime_type::MimeType::parse_with_fallback(
            sample,
            &display(path),
            tauri::utils::mime_type::MimeType::OctetStream,
        )
    })
}

pub(crate) fn stat(path: &str) -> Result<FileStat, String> {
    stat_with_root(path, None)
}

pub(crate) fn stat_with_root(path: &str, root: Option<&str>) -> Result<FileStat, String> {
    let path = absolute(path)?;
    if let Some(root_raw) = root.filter(|value| !value.trim().is_empty()) {
        let root_abs = absolute(root_raw)?;
        let canonical_root = fs::canonicalize(&root_abs)
            .map_err(|error| io_error("resolve workspace root", error))?;
        let canonical_target =
            fs::canonicalize(&path).map_err(|error| io_error("stat file", error))?;
        if !canonical_target.starts_with(&canonical_root) {
            return Err("permission: Link outside workspace".into());
        }
    }
    let metadata = fs::metadata(&path).map_err(|error| io_error("stat file", error))?;
    Ok(FileStat {
        path: display(&path),
        size: metadata.len(),
        mtime: mtime(&metadata),
        mime: mime(&path, &[]),
        is_file: metadata.is_file(),
    })
}

pub(crate) fn read_bytes(path: &str, max_bytes: Option<u64>) -> Result<BytesData, String> {
    let limit = limit(max_bytes, HARD_BYTES, HARD_BYTES)?;
    read_with_limit(path, limit)
}

pub(crate) fn read_with_limit(path: &str, limit: u64) -> Result<BytesData, String> {
    let (path, mut file, metadata) = open_regular(path)?;
    if metadata.len() > limit {
        return Err(format!(
            "too_large: File is {} bytes; limit is {limit}",
            metadata.len()
        ));
    }
    let bytes = bounded_read(&mut file, limit)?;
    if bytes.len() as u64 > limit {
        return Err("too_large: File grew beyond the read budget".into());
    }
    Ok(BytesData {
        mime: mime(&path, &bytes),
        size: bytes.len() as u64,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn stat_with_root_allows_contained_files_and_rejects_escapes() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let inside_file = root.path().join("note.mdown");
        let outside_file = outside.path().join("secret.md");
        fs::write(&inside_file, "ok").unwrap();
        fs::write(&outside_file, "nope").unwrap();

        let stat_ok = stat_with_root(
            &inside_file.to_string_lossy(),
            Some(&root.path().to_string_lossy()),
        )
        .unwrap();
        assert!(stat_ok.is_file);
        assert_eq!(stat_ok.mime, "text/markdown");

        let escape_err = stat_with_root(
            &outside_file.to_string_lossy(),
            Some(&root.path().to_string_lossy()),
        )
        .unwrap_err();
        assert!(escape_err.contains("outside workspace"), "{escape_err}");

        #[cfg(unix)]
        {
            let link = root.path().join("escape.md");
            std::os::unix::fs::symlink(&outside_file, &link).unwrap();
            let symlink_err = stat_with_root(
                &link.to_string_lossy(),
                Some(&root.path().to_string_lossy()),
            )
            .unwrap_err();
            assert!(symlink_err.contains("outside workspace"), "{symlink_err}");
        }
    }
}
