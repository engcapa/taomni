//! Private, disposable objects. No user worktree, inherited token, profile
//! credentials or external network endpoint is used. Optional reviewed
//! bytes have a separate one-use file and a read-only package DACL.
#[path = "workspace.rs"]
mod workspace;
use super::{Result, require, token, wide};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    mem::size_of,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::FromRawHandle,
    },
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ,
    },
};

pub(super) const ALLOWED: &str = "granted.sample";
pub(super) const DENIED: &str = "sealed.sample";
pub(super) const SAMPLE: &[u8] = b"taomni-isolation-fixture-v1";
const PROGRAM: &str = "taomni-cli.exe";
const MAX_CLI: u64 = 128 * 1024 * 1024;

struct Descriptor(PSECURITY_DESCRIPTOR);
impl Descriptor {
    fn new(user: &str, package: Option<&str>) -> Result<Self> {
        let mut sddl = format!("D:P(A;;FA;;;{user})");
        if let Some(sid) = package {
            sddl.push_str(&format!("(A;;GRGX;;;{sid})"));
        }
        Self::from_sddl(&sddl)
    }
    fn from_sddl(sddl: &str) -> Result<Self> {
        let name = wide(sddl)?;
        let mut raw = null_mut();
        require(
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    name.as_ptr(),
                    1,
                    &mut raw,
                    null_mut(),
                )
            } != 0,
        )?;
        Ok(Self(raw))
    }
    fn attrs(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
    fn create(&self, path: &Path) -> Result<File> {
        let path = wide(path.to_str().ok_or(())?)?;
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_WRITE,
                0,
                &self.attrs(),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        require(raw != INVALID_HANDLE_VALUE && !raw.is_null())?;
        // SAFETY: CreateFileW returned an owned file handle.
        Ok(unsafe { File::from_raw_handle(raw) })
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn pin(path: &Path, folder: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    let flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if folder {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
    let file = options
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(flags)
        .open(path)
        .map_err(|_| ())?;
    let meta = file.metadata().map_err(|_| ())?;
    require(
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if folder {
                meta.is_dir()
            } else {
                meta.is_file()
            },
    )?;
    Ok(file)
}

pub(super) struct Stage {
    pub root: PathBuf,
    pub exe: PathBuf,
    handles: Vec<File>,
    files: Vec<PathBuf>,
    removed: bool,
}
impl Stage {
    pub(super) fn create(cli: &Path, package: &str) -> Result<Self> {
        require(cli.is_absolute())?;
        let original = pin(cli, false)?;
        let size = original.metadata().map_err(|_| ())?.len();
        require((1..=MAX_CLI).contains(&size))?;
        let sid = token::current_user()?;
        let shared = Descriptor::new(&sid, Some(package))?;
        let private = Descriptor::new(&sid, None)?;
        let tmp = std::env::temp_dir().canonicalize().map_err(|_| ())?;
        let root = tmp.join(format!("taomni-agent-{}", uuid::Uuid::new_v4().simple()));
        let path = wide(root.to_str().ok_or(())?)?;
        require(unsafe { CreateDirectoryW(path.as_ptr(), &shared.attrs()) } != 0)?;
        let mut stage = Self {
            exe: root.join(PROGRAM),
            root,
            handles: Vec::new(),
            files: Vec::new(),
            removed: false,
        };
        stage.handles.push(pin(&stage.root, true)?);
        for (name, acl) in [(ALLOWED, &shared), (DENIED, &private)] {
            let target = stage.root.join(name);
            let mut f = acl.create(&target)?;
            stage.files.push(target.clone());
            f.write_all(SAMPLE).map_err(|_| ())?;
            drop(f);
            // Permit an attempted write so the negative test observes the ACL,
            // not a sharing violation caused by our own read handle.
            stage.handles.push(
                OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | 2)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(target)
                    .map_err(|_| ())?,
            );
        }
        let mut copy = shared.create(&stage.exe)?;
        stage.files.push(stage.exe.clone());
        let n = std::io::copy(&mut original.take(MAX_CLI + 1), &mut copy).map_err(|_| ())?;
        require(n == size)?;
        copy.sync_all().map_err(|_| ())?;
        drop(copy);
        stage.handles.push(pin(&stage.exe, false)?);
        Ok(stage)
    }

    pub(super) fn remove(&mut self) -> bool {
        if self.removed {
            return true;
        }
        self.handles.clear();
        self.files
            .retain(|path| std::fs::remove_file(path).is_err());
        self.removed = self.files.is_empty() && std::fs::remove_dir(&self.root).is_ok();
        self.removed
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

// Only a separate, pinned self-contained executable is made visible.
// Keep the handle on the measured copy through launch and shutdown.
fn matches_digest(mut file: &File, expected: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| ())?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        require(bytes <= MAX_CLI)?;
        hash.update(&buf[..n]);
    }
    require(bytes > 0 && hex::encode(hash.finalize()) == expected)
}

impl Stage {
    pub(super) fn verify_cli(&mut self, expected: &str) -> Result<()> {
        let file = pin(&self.exe, false)?;
        matches_digest(&file, expected)?;
        self.handles.push(file);
        Ok(())
    }

    pub(super) fn install_worker(
        &mut self,
        package: &str,
        origin: &Path,
        expected: &str,
        live: &impl Fn() -> bool,
    ) -> Result<PathBuf> {
        let source = pin(origin, false)?;
        let size = source.metadata().map_err(|_| ())?.len();
        require((1..=MAX_CLI).contains(&size))?;
        let acl = Descriptor::new(&token::current_user()?, Some(package))?;
        let path = self.root.join("taomni-acp.exe");
        let mut target = acl.create(&path)?;
        self.files.push(path.clone());
        let mut reader = source.take(MAX_CLI + 1);
        let mut bytes = 0u64;
        let mut buf = [0u8; 65536];
        loop {
            require(live())?;
            let n = reader.read(&mut buf).map_err(|_| ())?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            require(bytes <= size)?;
            target.write_all(&buf[..n]).map_err(|_| ())?;
        }
        require(bytes == size)?;
        target.sync_all().map_err(|_| ())?;
        drop(target);
        let pinned = pin(&path, false)?;
        matches_digest(&pinned, expected)?;
        self.handles.push(pinned);
        Ok(path)
    }
}
