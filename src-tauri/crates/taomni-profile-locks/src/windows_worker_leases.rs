//! Dedicated per-dispatch leases. Keep every ancestor pinned without
//! FILE_SHARE_DELETE across both publication and conditional retirement.
//! Never migrate a legacy ACL while publishing a live credential.
use super::*;

const MAX_LEASE: usize = 128;

struct WorkerRoot {
    base: Root,
    leases: Root,
    worker: Root,
    path: PathBuf,
}

fn private_root(path: &Path, create: bool) -> io::Result<Root> {
    if create {
        match create_private_directory(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let root = Root::pin(path, false)?;
    verify_root(&root)?;
    Ok(root)
}

fn verify_root(root: &Root) -> io::Result<()> {
    root.verify_container()?;
    if !root
        .dir
        .identity
        .verify_private_file_dacl(root.dir.handle.as_handle())
    {
        return Err(unsafe_object());
    }
    Ok(())
}

fn check_dispatch(id: &str) -> io::Result<()> {
    validate_name(id)?;
    if id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(unsafe_object());
    }
    Ok(())
}

impl WorkerRoot {
    fn pin(base: &Path, id: &str, create: bool) -> io::Result<Self> {
        check_dispatch(id)?;
        let root = match Root::pin(base, false) {
            Ok(root) => root,
            Err(e) if e.kind() == io::ErrorKind::NotFound && create => {
                let parent = Root::open(base.parent().ok_or_else(unsafe_object)?, false)?;
                if base.file_name() != Some(OsStr::new("worktrees")) {
                    return Err(unsafe_object());
                }
                match create_sqlite_directory(base) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
                parent.verify()?;
                Root::open(base, false)?
            }
            Err(e) => return Err(e),
        };
        let leases = private_root(&base.join(".leases"), create)?;
        let worker_path = base.join(".leases").join(id);
        let worker = private_root(&worker_path, create)?;
        let path = worker_path.join(format!("{id}.lease"));
        let owned = Self {
            base: root,
            leases,
            worker,
            path,
        };
        owned.recheck()?;
        Ok(owned)
    }

    fn recheck(&self) -> io::Result<()> {
        self.base.verify_container()?;
        verify_root(&self.leases)?;
        verify_root(&self.worker)
    }
}

pub fn write_worker_lease(base: &Path, dispatch: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    if bytes.is_empty() || bytes.len() > MAX_LEASE {
        return Err(unsafe_object());
    }
    let guard = WorkerRoot::pin(base, dispatch, true)?;
    let name = guard
        .path
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(unsafe_object)?;
    let replace =
        match guard
            .worker
            .dir
            .open_child(name, READ, SHARE_READ | SHARE_DELETE, OPEN, None)
        {
            Ok(file) => {
                guard.worker.dir.verify_private(&file, MAX_LEASE)?;
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
    guard.recheck()?;
    write_private_atomic(&guard.path, bytes, replace)?;
    guard.recheck()?;
    // Verify the published object by handle without reading its contents.
    let file = guard
        .worker
        .dir
        .open_child(name, READ, SHARE_READ | SHARE_DELETE, OPEN, None)?;
    guard.worker.dir.verify_private(&file, MAX_LEASE)?;
    Ok(guard.path)
}

pub fn remove_worker_lease_if(
    base: &Path,
    dispatch: &str,
    matches: impl FnOnce(&[u8]) -> bool,
) -> io::Result<bool> {
    let guard = WorkerRoot::pin(base, dispatch, false)?;
    remove_private_if(&guard.path, MAX_LEASE, |bytes| {
        guard.recheck().is_ok() && matches(bytes)
    })
}
