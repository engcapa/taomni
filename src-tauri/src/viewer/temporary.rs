//! Artifact ownership outlives views. Only exact registered paths/tokens release
//! TempDirs; callers never supply a deletion root. Exit drains the registry.
use super::paths::{display, file_name, io_error};
use super::{HARD_BYTES, TempFile};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

pub(super) mod mail;

/// Cleanup hooks run before owned temp dirs are removed. Feature owners such
/// as the local HTML browser register here so their resource sessions and
/// in-flight transports stop before their backing copies disappear.
type ShutdownHook = Box<dyn Fn() + Send + Sync>;
static SHUTDOWN_HOOKS: LazyLock<Mutex<Vec<ShutdownHook>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

pub(crate) fn register_shutdown_hook(hook: impl Fn() + Send + Sync + 'static) -> bool {
    let mut hooks = SHUTDOWN_HOOKS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if hooks.len() >= 16 {
        return false;
    }
    hooks.push(Box::new(hook));
    true
}

pub(super) struct OwnedTemp {
    directory: tempfile::TempDir,
    path: PathBuf,
    canonical: PathBuf,
}

impl OwnedTemp {
    fn registered_path(&self, path: &Path) -> bool {
        self.path == path
            || self.canonical == path
            || display(&self.path) == path.to_string_lossy()
            || display(&self.canonical) == path.to_string_lossy()
    }
}

struct Registration {
    artifact: Arc<OwnedTemp>,
    viewers: usize,
    release_requested: bool,
    mail: Option<mail::DeliveryState>,
}

fn registry() -> &'static Mutex<HashMap<String, Registration>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Registration>>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// A viewer keeps the registration itself live, including the single-file
/// permission check on refresh. An archive worker only leases the bytes.
/// An explicit token revocation invalidates both current and pending viewers.
pub(crate) struct TempViewer {
    token: String,
    owns_cleanup: bool,
}

impl TempViewer {
    /// Only a committed document takes over cleanup from its creator.
    pub(super) fn adopt(&mut self) {
        self.owns_cleanup = true;
    }
}

impl Drop for TempViewer {
    fn drop(&mut self) {
        let mut entries = registry().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = entries.get_mut(&self.token) else {
            return;
        };
        entry.viewers -= 1;
        entry.release_requested |= self.owns_cleanup;
        if entry.viewers == 0 && entry.release_requested {
            let removed = entries.remove(&self.token);
            drop(entries);
            // The final TempDir, possibly still leased by an archive worker,
            // must never perform file I/O while the registry is locked.
            drop(removed);
        }
    }
}

pub(crate) fn retain_temp_viewer(path: &Path) -> Result<TempViewer, String> {
    // Match the allocator's displayed name or the canonical name already
    // verified by Core. An IPC request cannot make us resolve another path.
    let mut entries = registry().lock().unwrap_or_else(|error| error.into_inner());
    let (token, entry) = entries
        .iter_mut()
        .find(|(_, entry)| entry.artifact.registered_path(path))
        .ok_or("permission: Path is not an owned viewer temp copy")?;
    if matches!(
        entry.mail,
        Some(mail::DeliveryState::Reserved | mail::DeliveryState::Writing)
    ) {
        return Err("permission: Attachment download in progress".into());
    }
    entry.viewers = entry
        .viewers
        .checked_add(1)
        .ok_or("permission: Too many viewers for this temporary file")?;
    Ok(TempViewer {
        token: token.clone(),
        owns_cleanup: false,
    })
}

pub(crate) fn create_temp(file_name_input: &str, bytes: &[u8]) -> Result<TempFile, String> {
    create_temp_with_limit(file_name_input, bytes, HARD_BYTES)
}

pub(crate) fn create_temp_with_limit(
    file_name_input: &str,
    bytes: &[u8],
    limit: u64,
) -> Result<TempFile, String> {
    register(file_name_input, bytes, limit, None)
}

fn register(
    file_name_input: &str,
    bytes: &[u8],
    limit: u64,
    mail: Option<mail::DeliveryState>,
) -> Result<TempFile, String> {
    let file_name = file_name(file_name_input)?;
    if bytes.len() as u64 > limit {
        return Err(format!("too_large: Temp copy exceeds {} MiB", limit >> 20));
    }
    let directory = tempfile::Builder::new()
        .prefix("taomni-viewer-")
        .tempdir()
        .map_err(|error| io_error("allocate viewer temp directory", error))?;
    let path = directory.path().join(file_name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| io_error("create viewer temp file", error))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| io_error("write viewer temp file", error))?;
    let canonical = path
        .canonicalize()
        .map_err(|error| io_error("resolve viewer temp file", error))?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let result = TempFile {
        path: display(&path),
        token: token.clone(),
    };
    registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(
            token,
            Registration {
                artifact: Arc::new(OwnedTemp {
                    directory,
                    path,
                    canonical,
                }),
                viewers: 0,
                release_requested: false,
                mail,
            },
        );
    Ok(result)
}

pub(crate) fn allocate_temp(file_name: &str) -> Result<TempFile, String> {
    create_temp(file_name, &[])
}

fn matches_owned_path(
    owned_path: &std::path::Path,
    candidate: &std::path::Path,
    candidate_canonical: Option<&PathBuf>,
    allow_leaf_symlink: bool,
) -> bool {
    if owned_path == candidate || display(owned_path) == candidate.to_string_lossy() {
        return true;
    }
    if !allow_leaf_symlink
        && std::fs::symlink_metadata(candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        return false;
    }
    candidate_canonical.is_some_and(|resolved| {
        owned_path
            .canonicalize()
            .is_ok_and(|owned| owned == *resolved)
    })
}

pub(super) fn lease(path: &std::path::Path) -> Option<Arc<OwnedTemp>> {
    let canonical = path.canonicalize().ok();
    registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .values()
        .find(|entry| matches_owned_path(&entry.artifact.path, path, canonical.as_ref(), false))
        .map(|entry| Arc::clone(&entry.artifact))
}

fn close(artifact: Arc<OwnedTemp>) -> Result<(), String> {
    if let Ok(artifact) = Arc::try_unwrap(artifact) {
        artifact
            .directory
            .close()
            .map_err(|error| io_error("release viewer temp file", error))?;
    }
    Ok(())
}

pub(crate) fn is_owned_temp(path: &std::path::Path) -> bool {
    let canonical = path.canonicalize().ok();
    let candidates = registry().lock().unwrap_or_else(|error| error.into_inner());
    candidates
        .values()
        .any(|entry| matches_owned_path(&entry.artifact.path, path, canonical.as_ref(), true))
}

pub(crate) fn release_temp(path: &str) -> Result<(), String> {
    let candidate = std::path::Path::new(path);
    let canonical = candidate.canonicalize().ok();
    let mut owned = registry().lock().unwrap_or_else(|error| error.into_inner());
    let token = owned
        .iter()
        .find(|(_, entry)| {
            matches_owned_path(&entry.artifact.path, candidate, canonical.as_ref(), false)
        })
        .map(|(token, _)| token.clone());
    if let Some(token) = token {
        let entry = owned.get_mut(&token).unwrap();
        if entry.viewers != 0 {
            entry.release_requested = true;
            return Ok(());
        }
        let artifact = owned.remove(&token).unwrap().artifact;
        drop(owned);
        close(artifact)
    } else {
        Err("permission: Path is not an owned viewer temp copy".into())
    }
}

pub(crate) fn release_temp_token(token: &str) -> Result<(), String> {
    let artifact = registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(token);
    match artifact {
        Some(entry) => close(entry.artifact),
        None => Err("permission: Unknown viewer temp token".into()),
    }
}

pub(crate) fn shutdown() {
    let hooks = {
        let mut registered = SHUTDOWN_HOOKS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        std::mem::take(&mut *registered)
    };
    for hook in hooks {
        hook();
    }
    super::archive::jobs::cancel_all();
    let removed =
        std::mem::take(&mut *registry().lock().unwrap_or_else(|error| error.into_inner()));
    drop(removed);
    super::media_stream::clear();
}
