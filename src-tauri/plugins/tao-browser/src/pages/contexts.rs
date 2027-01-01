//! One active CEF owner under the SDK's existing exclusive data lease.
//! Keep the owner marker if a process cannot be accounted for. Never
//! reclaim a stale engine profile on the strength of a failed IPC call.
use crate::{
    runtime::Owner,
    store::{redirected, unique},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use uuid::Uuid;

#[cfg(unix)]
fn same(a: &File, b: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (a.metadata()?, b.metadata()?);
    Ok(a.ino() == b.ino() && a.dev() == b.dev())
}

#[cfg(windows)]
pub(super) fn same(a: &File, b: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    fn key(handle: &File) -> io::Result<(u32, u32, u32)> {
        let mut data = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the file owns the live handle and data is writable.
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut data) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            data.dwVolumeSerialNumber,
            data.nFileIndexHigh,
            data.nFileIndexLow,
        ))
    }
    Ok(key(a)? == key(b)?)
}

fn denied() -> io::Error {
    io::Error::other("browser-profile-unavailable")
}

fn ordinary(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|v| v.is_dir() && !redirected(&v))
        && fs::canonicalize(path).is_ok_and(|p| p == path)
}

fn directory(parent: &Path, name: &str) -> io::Result<PathBuf> {
    if !ordinary(parent) {
        return Err(denied());
    }
    let path = parent.join(name);
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    if let Err(error) = builder.create(&path)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error);
    }
    if !ordinary(&path) {
        return Err(denied());
    }
    Ok(path)
}

// The idle SDK host may be terminated without unwinding. Only page workers
// should keep the owner marker alive. A dead weak reference by itself is
// never proof that the previous engine was reaped.
pub(super) struct Ticket {
    root: Weak<Root>,
    released: Arc<AtomicBool>,
}

impl Ticket {
    pub(super) fn available(&self) -> bool {
        self.root.upgrade().is_some_and(|root| root.available())
            || self.released.load(Ordering::Acquire)
    }

    pub(super) fn active(&self) -> Option<Arc<Root>> {
        self.root.upgrade()
    }
}

pub(super) struct Root {
    parent: PathBuf,
    path: PathBuf,
    marker: PathBuf,
    file: File,
    nonce: String,
    host: Uuid,
    generation: Uuid,
    uncertain: AtomicBool,
    released: Arc<AtomicBool>,
    pub(super) pool: Arc<super::connected::Pool>,
}

impl Root {
    pub(super) fn claim(data: &Path, owner: &Owner) -> io::Result<Arc<Self>> {
        if owner.host.is_nil()
            || owner.generation.is_nil()
            || !data.is_absolute()
            || !ordinary(data)
        {
            return Err(denied());
        }
        let path = directory(data, "cef")?;
        let marker = data.join(".cef-owner");
        let nonce = Uuid::new_v4().to_string();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&marker)?;
        file.try_lock().map_err(|_| denied())?;
        file.write_all(nonce.as_bytes())?;
        file.sync_all()?;
        if !unique(&file) || fs::canonicalize(&marker)? != marker {
            return Err(denied());
        }
        Ok(Arc::new(Self {
            parent: data.to_owned(),
            path,
            marker,
            file,
            nonce,
            host: owner.host,
            generation: owner.generation,
            uncertain: AtomicBool::new(false),
            released: Arc::default(),
            pool: Arc::default(),
        }))
    }

    pub(super) fn ticket(self: &Arc<Self>) -> Ticket {
        Ticket {
            root: Arc::downgrade(self),
            released: self.released.clone(),
        }
    }

    fn marker_intact(&self) -> bool {
        if !ordinary(&self.parent)
            || !unique(&self.file)
            || !fs::symlink_metadata(&self.marker)
                .is_ok_and(|m| m.is_file() && !redirected(&m) && m.len() == self.nonce.len() as u64)
            || !fs::canonicalize(&self.marker).is_ok_and(|p| p == self.marker)
        {
            return false;
        }
        File::open(&self.marker)
            .and_then(|other| same(&self.file, &other))
            .unwrap_or(false)
    }

    pub(super) fn available(&self) -> bool {
        !self.uncertain.load(Ordering::Acquire) && ordinary(&self.path) && self.marker_intact()
    }

    pub(super) fn context(self: &Arc<Self>, owner: &Owner, private: bool) -> io::Result<Context> {
        if owner.host != self.host
            || owner.generation != self.generation
            || owner.identity.is_nil()
            || !self.available()
        {
            return Err(denied());
        }
        let cache = if private {
            None
        } else {
            Some(directory(&self.path, &owner.identity.to_string())?)
        };
        Ok(Context {
            identity: owner.identity,
            root: self.clone(),
            cache,
        })
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        if !self.uncertain.load(Ordering::Acquire)
            && self.marker_intact()
            && fs::remove_file(&self.marker).is_ok()
        {
            self.released.store(true, Ordering::Release);
        }
    }
}

pub(crate) struct Context {
    identity: Uuid,
    root: Arc<Root>,
    cache: Option<PathBuf>,
}

impl Context {
    #[cfg(all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        any(test, feature = "windows-cef-candidate")
    ))]
    pub(super) fn runtime_nonce(&self) -> io::Result<Uuid> {
        Uuid::parse_str(&self.root.nonce).map_err(|_| denied())
    }

    pub(super) fn root(&self) -> &Path {
        &self.root.path
    }
    pub(super) fn cache(&self) -> Option<&Path> {
        self.cache.as_deref()
    }
    // The first page's pairing may have delayed this connection. Recheck
    // the root and cache immediately before launch or a new reservation.
    pub(super) fn admits(&self, owner: &Owner, private: bool) -> bool {
        self.identity == owner.identity
            && self.root.host == owner.host
            && self.root.generation == owner.generation
            && !owner.identity.is_nil()
            && self.root.available()
            && match self.cache() {
                Some(cache) => {
                    !private
                        && cache == self.root().join(owner.identity.to_string())
                        && ordinary(cache)
                }
                None => private,
            }
    }
    pub(super) fn current(&self) -> bool {
        !self.root.uncertain.load(Ordering::Acquire)
    }
    pub(super) fn quarantine(&self) {
        self.root.uncertain.store(true, Ordering::Release);
    }
}
