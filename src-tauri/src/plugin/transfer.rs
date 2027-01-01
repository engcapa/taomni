//! Lease-scoped binary transfer files under `<app-data>/plugins/<slug>/runtime/transfers/`.
//!
//! Large module conversions (such as Project MPX -> MSPDI and XML -> MPP) stage
//! binary inputs and outputs through core-owned temporary files rather than
//! Base64-encoded JSON-RPC chunks, keeping peak memory bounded and removing
//! staged files on release, cancellation, idle expiry, or plugin stop.
use super::{LifecycleState, PluginRegistry, vault_lifecycle::lock_until};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, atomic::Ordering};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) const MAX_TRANSFER_BYTES: u64 = 512 << 20;
pub(crate) const MAX_CHUNK_BYTES: usize = 8 << 20;
const MAX_ACTIVE_TRANSFERS: usize = 8;
const TRANSFER_IDLE: Duration = Duration::from_secs(15 * 60);
const ACCESS_TIMEOUT: Duration = Duration::from_secs(5);
const COPY_BUFFER_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StagedTransfer {
    pub token: String,
    pub size: u64,
}

struct TransferLease {
    slug: String,
    input: PathBuf,
    output: PathBuf,
    max_bytes: u64,
    written: u64,
    touched: Instant,
}

impl TransferLease {
    fn remove_files(&self) {
        let _ = fs::remove_file(&self.input);
        let _ = fs::remove_file(&self.output);
    }
}

static TRANSFERS: LazyLock<Mutex<HashMap<Uuid, TransferLease>>> = LazyLock::new(Default::default);

fn transfer_dir(registry: &PluginRegistry, slug: &str) -> PathBuf {
    registry.root().join(slug).join("runtime").join("transfers")
}

fn require_transfer_access(
    registry: &PluginRegistry,
    slug: &str,
    version: Option<&str>,
) -> Result<PathBuf, String> {
    let _lifecycle = lock_until(
        &registry.lifecycle,
        Instant::now() + ACCESS_TIMEOUT,
        "Module lifecycle",
    )
    .map_err(|error| format!("busy: {error}"))?;
    if registry.shutting_down.load(Ordering::Acquire)
        || registry.quiescence.load(Ordering::Acquire) != 0
    {
        return Err("revoked: Module operations are suspended".into());
    }
    let record = registry
        .get(slug)
        .filter(|record| {
            record.state == LifecycleState::Enabled
                && record.manifest.permissions.contains("fs.readUserFile")
                && version.is_none_or(|expected| record.manifest.version == expected)
        })
        .ok_or("revoked: Module has no current binary transfer access")?;
    // This can outlive the lifecycle guard. Do not let an owner review
    // race a binary transfer, even before the token is registered.
    registry.note_renderer_access(slug);
    let dir = transfer_dir(registry, &record.manifest.slug);
    prepare_dir(&dir)?;
    Ok(dir)
}

fn prepare_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|error| format!("Failed to prepare transfer directory: {error}"))?;
    let metadata = fs::symlink_metadata(dir)
        .map_err(|error| format!("Failed to inspect transfer directory: {error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Invalid plugin transfer directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

fn open_write_file(path: &Path, create_new: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Transfer target must be a regular file",
        ));
    }
    Ok(file)
}

fn open_read_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Transfer file must be a regular file",
        ));
    }
    Ok(file)
}

fn clamp_limit(max_bytes: Option<u64>) -> Result<u64, String> {
    let limit = max_bytes.unwrap_or(MAX_TRANSFER_BYTES);
    if limit == 0 || limit > MAX_TRANSFER_BYTES {
        return Err("too_large: Transfer size limit exceeds 512 MiB".into());
    }
    Ok(limit)
}

fn prune_expired(map: &mut HashMap<Uuid, TransferLease>, now: Instant) {
    let expired: Vec<Uuid> = map
        .iter()
        .filter(|(_, lease)| now.saturating_duration_since(lease.touched) >= TRANSFER_IDLE)
        .map(|(id, _)| *id)
        .collect();
    for id in expired {
        if let Some(lease) = map.remove(&id) {
            lease.remove_files();
        }
    }
}

fn insert_lease(
    slug: &str,
    dir: &Path,
    max_bytes: u64,
    written: u64,
) -> Result<(Uuid, PathBuf), String> {
    let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
    prune_expired(&mut map, Instant::now());
    if map.len() >= MAX_ACTIVE_TRANSFERS {
        return Err("busy: Too many active module transfers. Try again shortly.".into());
    }
    let id = Uuid::new_v4();
    let input = dir.join(format!("{id}.in"));
    let output = dir.join(format!("{id}.out"));
    map.insert(
        id,
        TransferLease {
            slug: slug.to_owned(),
            input: input.clone(),
            output,
            max_bytes,
            written,
            touched: Instant::now(),
        },
    );
    Ok((id, input))
}

/// Stream an approved user document directly into a lease-scoped transfer input file.
pub(crate) fn stage_approved_file(
    registry: &PluginRegistry,
    protected_roots: &[&Path],
    path: &str,
    slug: &str,
    version: &str,
    max_bytes: Option<u64>,
) -> Result<StagedTransfer, String> {
    let limit = clamp_limit(max_bytes)?;
    let approved = crate::viewer::document_access::approved_path(
        registry,
        protected_roots,
        path,
        slug,
        version,
    )?;
    let dir = require_transfer_access(registry, slug, Some(version))?;
    let mut source = open_read_file(&approved)
        .map_err(|error| format!("Failed to read source document: {error}"))?;
    let meta_len = source
        .metadata()
        .map_err(|error| format!("Failed to inspect source document: {error}"))?
        .len();
    if meta_len == 0 {
        return Err("Source document is empty".into());
    }
    if meta_len > limit {
        return Err(format!("too_large: File exceeds {limit} bytes"));
    }

    let (id, input) = insert_lease(slug, &dir, limit, 0)?;
    let staged = (|| -> Result<u64, String> {
        let mut target = open_write_file(&input, true)
            .map_err(|error| format!("Failed to create transfer file: {error}"))?;
        let mut buf = vec![0u8; COPY_BUFFER_BYTES];
        let mut total = 0u64;
        loop {
            let count = source
                .read(&mut buf)
                .map_err(|error| format!("Failed to read source document: {error}"))?;
            if count == 0 {
                break;
            }
            total = total
                .checked_add(count as u64)
                .filter(|sum| *sum <= limit)
                .ok_or_else(|| format!("too_large: File exceeds {limit} bytes"))?;
            target
                .write_all(&buf[..count])
                .map_err(|error| format!("Failed to write transfer file: {error}"))?;
        }
        target
            .flush()
            .map_err(|error| format!("Failed to flush transfer file: {error}"))?;
        Ok(total)
    })();

    match staged {
        Ok(size) => {
            let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(lease) = map.get_mut(&id) {
                lease.written = size;
                lease.touched = Instant::now();
            }
            Ok(StagedTransfer {
                token: id.to_string(),
                size,
            })
        }
        Err(error) => {
            release_token(slug, &id.to_string());
            Err(error)
        }
    }
}

/// Write or append raw binary bytes directly into a lease-scoped transfer input file.
pub(crate) fn write_chunk(
    registry: &PluginRegistry,
    slug: &str,
    token: Option<&str>,
    offset: u64,
    bytes: &[u8],
    max_bytes: Option<u64>,
) -> Result<StagedTransfer, String> {
    let limit = clamp_limit(max_bytes)?;
    if bytes.is_empty() || bytes.len() > MAX_CHUNK_BYTES {
        return Err("Invalid binary transfer chunk size".into());
    }
    let dir = require_transfer_access(registry, slug, None)?;
    match token {
        None => {
            if offset != 0 {
                return Err("Binary transfer must start at offset 0".into());
            }
            let chunk_len = bytes.len() as u64;
            if chunk_len > limit {
                return Err(format!("too_large: Transfer exceeds {limit} bytes"));
            }
            let (id, input) = insert_lease(slug, &dir, limit, 0)?;
            let write_result = open_write_file(&input, true).and_then(|mut file| {
                file.write_all(bytes)?;
                file.flush()
            });
            if let Err(error) = write_result {
                release_token(slug, &id.to_string());
                return Err(format!("Failed to write transfer file: {error}"));
            }
            let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(lease) = map.get_mut(&id) {
                lease.written = chunk_len;
                lease.touched = Instant::now();
            }
            Ok(StagedTransfer {
                token: id.to_string(),
                size: chunk_len,
            })
        }
        Some(raw_token) => {
            let id = Uuid::parse_str(raw_token).map_err(|_| "Invalid transfer token")?;
            let (input, next_size) = {
                let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
                prune_expired(&mut map, Instant::now());
                let lease = map
                    .get_mut(&id)
                    .filter(|lease| lease.slug == slug)
                    .ok_or("This binary transfer expired. Try again.")?;
                if offset != lease.written {
                    return Err("Binary transfer chunk is out of sequence".into());
                }
                let next_size = lease
                    .written
                    .checked_add(bytes.len() as u64)
                    .filter(|sum| *sum <= lease.max_bytes.min(limit))
                    .ok_or_else(|| format!("too_large: Transfer exceeds {limit} bytes"))?;
                lease.touched = Instant::now();
                (lease.input.clone(), next_size)
            };
            let write_result = open_write_file(&input, false).and_then(|mut file| {
                file.write_all(bytes)?;
                file.flush()
            });
            if let Err(error) = write_result {
                release_token(slug, raw_token);
                return Err(format!("Failed to append transfer file: {error}"));
            }
            let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(lease) = map.get_mut(&id) {
                lease.written = next_size;
                lease.touched = Instant::now();
            }
            Ok(StagedTransfer {
                token: raw_token.to_owned(),
                size: next_size,
            })
        }
    }
}

/// Read the host-produced binary output file for an active transfer lease.
pub(crate) fn read_output(
    registry: &PluginRegistry,
    slug: &str,
    token: &str,
    max_bytes: Option<u64>,
) -> Result<Vec<u8>, String> {
    let limit = clamp_limit(max_bytes)?;
    let _ = require_transfer_access(registry, slug, None)?;
    let id = Uuid::parse_str(token).map_err(|_| "Invalid transfer token")?;
    let output = {
        let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
        prune_expired(&mut map, Instant::now());
        let lease = map
            .get_mut(&id)
            .filter(|lease| lease.slug == slug)
            .ok_or("This binary transfer expired. Try again.")?;
        lease.touched = Instant::now();
        lease.output.clone()
    };
    let file = open_read_file(&output)
        .map_err(|error| format!("Failed to open transfer output: {error}"))?;
    let meta_len = file
        .metadata()
        .map_err(|error| format!("Failed to inspect transfer output: {error}"))?
        .len();
    if meta_len == 0 || meta_len > limit {
        return Err("Transfer output has an invalid size".into());
    }
    let mut bytes = Vec::with_capacity(meta_len.min(16 << 20) as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Failed to read transfer output: {error}"))?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err("Transfer output has an invalid size".into());
    }
    Ok(bytes)
}

/// Release one transfer lease and immediately delete its staged input/output files.
pub(crate) fn release_token(slug: &str, token: &str) {
    let Ok(id) = Uuid::parse_str(token) else {
        return;
    };
    let removed = {
        let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&id).is_some_and(|lease| lease.slug == slug) {
            map.remove(&id)
        } else {
            None
        }
    };
    if let Some(lease) = removed {
        lease.remove_files();
    }
}

pub(super) fn transfer_idle(slug: &str) -> bool {
    TRANSFERS
        .try_lock()
        .is_ok_and(|map| !map.values().any(|lease| lease.slug == slug))
}

/// Remove all active transfer leases and stale transfer files for a stopped plugin.
pub(crate) fn clear_for_plugin(slug: &str, plugins_root: &Path) {
    let removed: Vec<TransferLease> = {
        let mut map = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<Uuid> = map
            .iter()
            .filter(|(_, lease)| lease.slug == slug)
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter().filter_map(|id| map.remove(&id)).collect()
    };
    for lease in removed {
        lease.remove_files();
    }
    let dir = plugins_root.join(slug).join("runtime").join("transfers");
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| matches!(ext, "in" | "out"))
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{ModuleManifest, verify::test_support::verified_package};

    fn enabled_project_registry() -> (tempfile::TempDir, PluginRegistry, ModuleManifest) {
        let dir = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(dir.path().join("plugins"));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-project/module.json"))
                .unwrap();
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(&manifest.slug, true).unwrap();
        (dir, registry, manifest)
    }

    #[test]
    fn chunked_binary_write_output_read_and_release_remove_staged_files() {
        let (_dir, registry, manifest) = enabled_project_registry();
        let first = write_chunk(&registry, &manifest.slug, None, 0, b"hello ", Some(16)).unwrap();
        assert_eq!(first.size, 6);
        let second = write_chunk(
            &registry,
            &manifest.slug,
            Some(&first.token),
            6,
            b"world",
            Some(16),
        )
        .unwrap();
        assert_eq!(second.size, 11);

        let dir = transfer_dir(&registry, &manifest.slug);
        let input = dir.join(format!("{}.in", first.token));
        let output = dir.join(format!("{}.out", first.token));
        assert_eq!(fs::read(&input).unwrap(), b"hello world");

        fs::write(&output, b"<Project/>").unwrap();
        let out = read_output(&registry, &manifest.slug, &first.token, Some(64)).unwrap();
        assert_eq!(out, b"<Project/>");
        assert!(read_output(&registry, &manifest.slug, &first.token, Some(4)).is_err());

        release_token(&manifest.slug, &first.token);
        assert!(!input.exists());
        assert!(!output.exists());
    }

    #[test]
    fn enforces_size_bounds_and_clears_files_when_plugin_stops() {
        let (dir, registry, manifest) = enabled_project_registry();
        let source = dir.path().join("sample.mpx");
        fs::write(&source, b"MPX,12345").unwrap();
        let protected_data = dir.path().join("protected");
        fs::create_dir_all(&protected_data).unwrap();

        assert!(
            stage_approved_file(
                &registry,
                &[protected_data.as_path()],
                source.to_str().unwrap(),
                &manifest.slug,
                &manifest.version,
                Some(4),
            )
            .is_err()
        );

        let staged = stage_approved_file(
            &registry,
            &[protected_data.as_path()],
            source.to_str().unwrap(),
            &manifest.slug,
            &manifest.version,
            Some(64),
        )
        .unwrap();
        assert_eq!(staged.size, 9);
        let input = transfer_dir(&registry, &manifest.slug).join(format!("{}.in", staged.token));
        assert!(input.exists());

        clear_for_plugin(&manifest.slug, registry.root());
        assert!(!input.exists());
    }
}
