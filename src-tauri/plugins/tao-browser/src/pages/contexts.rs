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

pub(super) fn ordinary(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|v| v.is_dir() && !redirected(&v))
        && fs::canonicalize(path).is_ok_and(|p| p == path)
}

pub(crate) fn directory(parent: &Path, name: &str) -> io::Result<PathBuf> {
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
    shared: bool,
    compromised: Arc<AtomicBool>,
    root: Weak<Root>,
    uncertain: Arc<AtomicBool>,
    released: Arc<AtomicBool>,
}

impl Ticket {
    pub(super) fn shared(&self) -> bool {
        // Never treat a substituted marker as evidence of independence.
        self.shared
            || self.compromised.load(Ordering::Acquire)
            || self.root.upgrade().is_some_and(|root| !root.intact())
    }
    pub(super) fn available(&self) -> bool {
        self.root.upgrade().is_some_and(|root| root.available())
            || self.released.load(Ordering::Acquire)
    }

    pub(super) fn quarantined(&self) -> bool {
        self.uncertain.load(Ordering::Acquire)
            || self.root.upgrade().is_some_and(|root| !root.available())
    }

    pub(super) fn released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    pub(super) fn active(&self) -> Option<Arc<Root>> {
        self.root.upgrade()
    }
}

pub(super) struct Root {
    parent: PathBuf,
    path: PathBuf,
    marker: PathBuf,
    file: Option<File>,
    temporary: Option<super::temporary::Temporary>,
    isolated: bool,
    borrowed: Option<super::owners::Borrowed>,
    nonce: String,
    host: Uuid,
    generation: Uuid,
    uncertain: Arc<AtomicBool>,
    released: Arc<AtomicBool>,
    compromised: Arc<AtomicBool>,
    pub(super) pool: Arc<super::connected::Pool>,
    pub(super) devices: Arc<std::sync::Mutex<taomni_browser_routing::media::Session>>,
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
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
            file: Some(file),
            temporary: None,
            isolated: false,
            borrowed: None,
            nonce,
            host: owner.host,
            generation: owner.generation,
            uncertain: Arc::default(),
            released: Arc::default(),
            compromised: Arc::default(),
            pool: Arc::default(),
            devices: Default::default(),
        }))
    }

    pub(super) fn temporary(data: &Path, owner: &Owner) -> io::Result<Arc<Self>> {
        let temporary = super::temporary::Temporary::create(data, owner.generation)?;
        let mut root = Self::claim(temporary.path(), owner)?;
        Arc::get_mut(&mut root).ok_or_else(denied)?.temporary = Some(temporary);
        Ok(root)
    }

    pub(super) fn adopt(mut self: Arc<Self>, data: &Path, owner: &Owner) -> io::Result<Arc<Self>> {
        let root = Arc::get_mut(&mut self).ok_or_else(denied)?;
        root.borrowed = super::owners::Borrowed::acquire(data, &root.path, owner.identity)?;
        root.isolated = root.borrowed.is_none();
        Ok(self)
    }

    pub(super) fn ticket(self: &Arc<Self>) -> Ticket {
        Ticket {
            // The original root and any cache borrowed from it still
            // share V2 ownership and must block each other's admission.
            shared: self.temporary.is_none() && !self.isolated,
            compromised: self.compromised.clone(),
            root: Arc::downgrade(self),
            released: self.released.clone(),
            uncertain: self.uncertain.clone(),
        }
    }

    fn marker_intact(&self) -> bool {
        let Some(file) = &self.file else { return false };
        let mut nonce = [0; 36];
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, &mut nonce, 0);
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, &mut nonce, 0);
        if !ordinary(&self.parent)
            || !matches!(read, Ok(36))
            || nonce != self.nonce.as_bytes()
            || !unique(file)
            || !fs::symlink_metadata(&self.marker)
                .is_ok_and(|m| m.is_file() && !redirected(&m) && m.len() == self.nonce.len() as u64)
            || !fs::canonicalize(&self.marker).is_ok_and(|p| p == self.marker)
        {
            return false;
        }
        File::open(&self.marker)
            .and_then(|other| same(file, &other))
            .unwrap_or(false)
    }

    fn intact(&self) -> bool {
        if !ordinary(&self.path) || !self.marker_intact() {
            self.compromised.store(true, Ordering::Release);
        }
        !self.compromised.load(Ordering::Acquire)
    }

    pub(super) fn available(&self) -> bool {
        !self.uncertain.load(Ordering::Acquire) && self.intact()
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
            launch: Uuid::new_v4(),
            relay: None,
            identity: owner.identity,
            root: self.clone(),
            cache,
        })
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        if self.intact()
            && !self.uncertain.load(Ordering::Acquire)
            && self
                .borrowed
                .as_ref()
                .is_none_or(|cache| cache.restore().is_ok())
            && fs::remove_file(&self.marker).is_ok()
        {
            drop(self.file.take());
            if let Some(temporary) = &self.temporary {
                // A locked cache remains isolated for verified cleanup retry.
                let _ = temporary.clean();
            }
            self.released.store(true, Ordering::Release);
        } else {
            // Do not release a failed lease. Under the original writer lock,
            // preserve independent OS retirement evidence for a later boot.
            #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
            if self.uncertain.load(Ordering::Acquire)
                && self.intact()
                && let (Some(temporary), Some(file)) = (&self.temporary, &self.file)
            {
                let _ = temporary.seal_exit(file);
            }
            self.uncertain.store(true, Ordering::Release);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Context {
    pub(super) launch: Uuid,
    pub(super) relay: Option<Arc<super::relay::Relay>>,
    identity: Uuid,
    root: Arc<Root>,
    cache: Option<PathBuf>,
}

impl Context {
    #[cfg(any(
        all(unix, feature = "posix-cef-candidate"),
        all(
            windows,
            any(target_arch = "x86_64", target_arch = "aarch64"),
            any(test, feature = "windows-cef-candidate")
        )
    ))]
    pub(super) fn runtime_nonce(&self) -> io::Result<Uuid> {
        Uuid::parse_str(&self.root.nonce).map_err(|_| denied())
    }

    #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
    pub(super) fn prepare_private_exit(&self, nonce: Uuid) -> io::Result<()> {
        if let Some(temp) = &self.root.temporary {
            temp.prepare_exit(self.launch, nonce)?;
        }
        Ok(())
    }

    #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
    pub(super) fn private_engine_reaped(&self) {
        if let Some(temp) = &self.root.temporary {
            temp.reaped(self.launch);
        }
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
            && !self.root.compromised.load(Ordering::Acquire)
    }
    pub(super) fn quarantine(&self) {
        self.root.uncertain.store(true, Ordering::Release);
    }
}
