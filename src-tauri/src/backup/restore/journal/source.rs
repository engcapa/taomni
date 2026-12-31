//! One trusted read, including the bytes parsed or copied. Store only
//! per-attempt observations, never write a reconstructed historical hash.
use super::no_symlink_ancestors;
use crate::plugin::data_contract::require_file;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufReader, Read},
    path::Path,
};
use zeroize::Zeroizing;

const CHANGED: &str = "Cannot verify a restore source. Keep the original journal, instruction, staging and backups. Stop if an original is missing, shared, linked or changed.";

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, PartialEq, Eq)]
struct Identity {
    length: u64,
    binding: [u8; 32],
}

impl Identity {
    fn current(path: &Path, file: &File) -> Result<Self> {
        let meta = file.metadata().map_err(|_| CHANGED)?;
        require_file(&meta).map_err(|_| CHANGED)?;
        #[cfg(windows)]
        let binding =
            taomni_profile_locks::windows_private_files::pending_agent_restore::restart_identity(
                path, file,
            )
            .map_err(|_| CHANGED)?;
        #[cfg(unix)]
        let binding = {
            use std::os::unix::fs::MetadataExt;
            let named = path.symlink_metadata().map_err(|_| CHANGED)?;
            require_file(&named).map_err(|_| CHANGED)?;
            if (named.dev(), named.ino()) != (meta.dev(), meta.ino()) {
                return Err(CHANGED.into());
            }
            let mut hash = Sha256::new();
            hash.update(meta.dev().to_le_bytes());
            hash.update(meta.ino().to_le_bytes());
            hash.update(meta.ctime().to_le_bytes());
            hash.update(meta.ctime_nsec().to_le_bytes());
            hash.update(meta.mtime().to_le_bytes());
            hash.update(meta.mtime_nsec().to_le_bytes());
            hash.finalize().into()
        };
        #[cfg(not(any(unix, windows)))]
        let binding = return Err(CHANGED.into());
        Ok(Self {
            length: meta.len(),
            binding,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    identity: Identity,
    digest: [u8; 32],
}

/// Only NotFound means absence. A dangling link, directory, untrusted ACL
/// or inaccessible parent cannot be classified as an empty slot.
pub(super) fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            require_file(&meta).map_err(|_| CHANGED)?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(CHANGED.into()),
    }
}

fn open(path: &Path) -> Result<(File, Identity)> {
    no_symlink_ancestors(path).map_err(|_| CHANGED)?;
    if !present(path)? {
        return Err(CHANGED.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Share read only. No reparse traversal, writers or renames while
        // inspecting a saved file or a control document.
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    let file = options.open(path).map_err(|_| CHANGED)?;
    let identity = Identity::current(path, &file)?;
    Ok((file, identity))
}

struct Measured<'a> {
    source: io::Take<&'a File>,
    consumed: u64,
    hash: Sha256,
}

struct HashedWrite(Sha256);
impl io::Write for HashedWrite {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Measured<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read(buf)?;
        self.consumed += n as u64;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

fn read_checked<T>(
    path: &Path,
    consume: impl FnOnce(&mut Measured<'_>) -> Result<T>,
) -> Result<(T, Stamp)> {
    let (file, identity) = open(path)?;
    let mut stream = Measured {
        source: (&file).take(identity.length.checked_add(1).ok_or(CHANGED)?),
        consumed: 0,
        hash: Sha256::new(),
    };
    let parsed = consume(&mut stream)?;
    if stream.consumed != identity.length || Identity::current(path, &file)? != identity {
        return Err(CHANGED.into());
    }
    Ok((
        parsed,
        Stamp {
            identity,
            digest: stream.hash.finalize().into(),
        },
    ))
}

pub(super) fn document<T: DeserializeOwned>(path: &Path, error: &str) -> Result<(T, Stamp)> {
    // Current journals can include large legacy plug-in and mail inventories.
    // Parse from the held file, without copying the whole raw document to RAM.
    read_checked(path, |source| {
        serde_json::from_reader(BufReader::new(source)).map_err(|_| error.to_owned())
    })
}

impl Stamp {
    pub(super) fn capture(path: &Path) -> Result<Self> {
        let (_, stamp) = read_checked(path, |source| {
            let mut buffer = Zeroizing::new(vec![0u8; 64 * 1024]);
            while source.read(&mut buffer).map_err(|_| CHANGED)? != 0 {}
            Ok(())
        })?;
        Ok(stamp)
    }

    pub(super) fn optional(path: &Path) -> Result<Option<Self>> {
        if !present(path)? {
            return Ok(None);
        }
        Self::capture(path).map(Some)
    }

    pub(super) fn recheck(&self, path: &Path) -> Result<()> {
        if Self::capture(path)? != *self {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn check_optional(path: &Path, witness: Option<&Self>) -> Result<()> {
        if let Some(stamp) = witness {
            stamp.recheck(path)
        } else if present(path)? {
            Err(CHANGED.into())
        } else {
            Ok(())
        }
    }

    // Bounded open handles even for a journal with thousands of destinations.
    // The held file lives through publication of the selected copy.
    pub(super) fn reopen(&self, path: &Path) -> Result<File> {
        let (file, actual) = open(path)?;
        if actual != self.identity {
            return Err(CHANGED.into());
        }
        Ok(file)
    }

    // A rename changes the path and may change ctime. Pin just the
    // file object across this one rename, then take a fresh full Stamp
    // at its private destination. Ordinary source opens stay read-only.
    pub(super) fn for_rename(&self, path: &Path) -> Result<same_file::Handle> {
        let file = self.reopen(path)?;
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            // Keep the original restrictive handle until the second handle
            // has been verified against the same parent and private file.
            let movable = OpenOptions::new()
                .read(true)
                .share_mode(1 | 4)
                .custom_flags(0x0020_0000)
                .open(path)
                .map_err(|_| CHANGED)?;
            self.verify_held(path, &movable)?;
            drop(file);
            movable
        };
        same_file::Handle::from_file(file).map_err(|_| CHANGED.into())
    }

    pub(super) fn verify_held(&self, path: &Path, file: &File) -> Result<()> {
        if Identity::current(path, file)? != self.identity {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn hash(&self) -> String {
        hex::encode(self.digest)
    }
    pub(super) fn len(&self) -> u64 {
        self.identity.length
    }

    // Match the exact bytes being published, including when an old
    // unbound journal supplied no durable checksum. Preserve ordinary
    // copy permissions on the private temporary object only.
    pub(super) fn copy_to(&self, path: &Path, input: &File, output: &mut File) -> Result<()> {
        let mut source = Measured {
            source: input.take(self.len().checked_add(1).ok_or(CHANGED)?),
            consumed: 0,
            hash: Sha256::new(),
        };
        let mut buffer = Zeroizing::new(vec![0u8; 64 * 1024]);
        loop {
            let n = source.read(&mut buffer).map_err(|_| CHANGED)?;
            if n == 0 {
                break;
            }
            if source.consumed > self.len() {
                return Err(CHANGED.into());
            }
            std::io::Write::write_all(output, &buffer[..n]).map_err(|_| CHANGED)?;
        }
        let digest: [u8; 32] = source.hash.finalize().into();
        if source.consumed != self.len() || digest != self.digest {
            return Err(CHANGED.into());
        }
        self.verify_held(path, input)?;
        let permissions = input.metadata().map_err(|_| CHANGED)?.permissions();
        output.set_permissions(permissions).map_err(|_| CHANGED)?;
        Ok(())
    }

    pub(super) fn verify_serialized(&self, value: &impl serde::Serialize) -> Result<()> {
        let mut hash = HashedWrite(Sha256::new());
        serde_json::to_writer_pretty(&mut hash, value).map_err(|_| CHANGED)?;
        let expected: [u8; 32] = hash.0.finalize().into();
        if expected != self.digest {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}
