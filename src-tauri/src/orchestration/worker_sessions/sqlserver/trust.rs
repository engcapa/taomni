//! Tiberius accepts a path, not an in-memory CA. The only usable path is a
//! digest name in a root-managed directory. Never create, import or replace it.
use super::super::verified_tls;
use super::{Failure, digest};
use Failure::Permissions;
use std::{
    fs::{File, Metadata, OpenOptions, symlink_metadata},
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};

type Result<T> = std::result::Result<T, Failure>;
const ROOT: &str = "/etc/taomni/agent/sqlserver";
const MAX: u64 = 32768;

#[derive(PartialEq, Eq, Clone)]
struct Stamp {
    device: u64,
    inode: u64,
    uid: u32,
    mode: u32,
    links: u64,
    bytes: u64,
    changed: (i64, i64),
}
impl From<Metadata> for Stamp {
    fn from(m: Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            uid: m.uid(),
            mode: m.mode(),
            links: m.nlink(),
            bytes: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}
impl Stamp {
    fn safe(&self, dir: bool) -> bool {
        self.uid == 0
            && self.mode & 0o022 == 0
            && self.inode != 0
            && if dir {
                self.mode & libc::S_IFMT == libc::S_IFDIR
            } else {
                self.mode & libc::S_IFMT == libc::S_IFREG
                    && self.links == 1
                    && (1..=MAX).contains(&self.bytes)
            }
    }
}
fn name(sha: &str) -> Result<String> {
    digest(sha)
        .then(|| format!("{ROOT}/{sha}.pem"))
        .ok_or(Permissions)
}
fn path_stamps(path: &str) -> Result<Vec<Stamp>> {
    let mut stamps = Vec::new();
    for entry in Path::new(path)
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let stamp = Stamp::from(symlink_metadata(entry).map_err(|_| Permissions)?);
        if !stamp.safe(entry != Path::new(path)) {
            return Err(Permissions);
        }
        stamps.push(stamp)
    }
    Ok(stamps)
}

pub(super) struct Root {
    file: File,
    path: String,
    original: Vec<Stamp>,
}
impl Root {
    pub(super) fn load(sha: &str) -> Result<Arc<Self>> {
        // SAFETY: reading process IDs takes no pointers or mutable arguments.
        let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
        if real == 0 || effective != real {
            return Err(Permissions);
        }
        let path = name(sha)?;
        let original = path_stamps(&path)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|_| Permissions)?;
        let state = Arc::new(Self {
            file,
            path,
            original,
        });
        let stamp = state.check()?;
        let mut data = vec![0u8; stamp.bytes as usize];
        state
            .file
            .read_exact_at(&mut data, 0)
            .map_err(|_| Permissions)?;
        let der =
            verified_tls::trust_anchor(std::str::from_utf8(&data).map_err(|_| Permissions)?, sha)?;
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(rustls::pki_types::CertificateDer::from(der))
            .map_err(|_| Permissions)?;
        state.check()?;
        Ok(state)
    }
    fn check(&self) -> Result<Stamp> {
        let stamp = Stamp::from(self.file.metadata().map_err(|_| Permissions)?);
        if self.original.last() != Some(&stamp) || path_stamps(&self.path)? != self.original {
            return Err(Permissions);
        }
        Ok(stamp)
    }
    pub(super) fn current(&self) -> bool {
        self.check().is_ok()
    }
    pub(super) fn path(&self) -> &str {
        &self.path
    }
}

pub(super) enum Evidence {
    Original(Arc<Root>),
    #[cfg(test)]
    Synthetic,
}
impl Evidence {
    pub(super) fn current(&self) -> bool {
        match self {
            Self::Original(ca) => ca.current(),
            #[cfg(test)]
            Self::Synthetic => true,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn stamp() -> Stamp {
        Stamp {
            device: 1,
            inode: 17,
            uid: 0,
            mode: libc::S_IFREG | 0o644,
            links: 1,
            bytes: 2290,
            changed: (1, 8),
        }
    }
    #[test]
    fn r1126_sqlserver_trust_is_one_fixed_digest_filename_not_a_user_chosen_path() {
        let digest = "b".repeat(64);
        assert_eq!(
            name(&digest).unwrap(),
            format!("/etc/taomni/agent/sqlserver/{digest}.pem")
        );
        for bad in [
            "",
            "/tmp/other.pem",
            "../sibling",
            &"0".repeat(64),
            &"A".repeat(64),
            &"a".repeat(65),
        ] {
            assert!(name(bad).is_err())
        }
    }
    #[test]
    fn r1126_sqlserver_requires_root_only_writers_regular_pem_and_nonreplaceable_ancestors() {
        let original = stamp();
        assert!(original.safe(false) && !original.safe(true));
        for mode in [
            libc::S_IFLNK | 0o444,
            libc::S_IFREG | 0o664,
            libc::S_IFIFO | 0o400,
            libc::S_IFREG | 0o606,
        ] {
            assert!(!Stamp { mode, ..stamp() }.safe(false))
        }
        for bad in [
            Stamp {
                uid: 1000,
                ..stamp()
            },
            Stamp {
                inode: 0,
                ..stamp()
            },
            Stamp {
                links: 2,
                ..stamp()
            },
            Stamp {
                bytes: 0,
                ..stamp()
            },
            Stamp {
                bytes: MAX + 1,
                ..stamp()
            },
        ] {
            assert!(!bad.safe(false))
        }
        for mode in [
            libc::S_IFDIR | 0o775,
            libc::S_IFDIR | 0o777,
            libc::S_IFLNK | 0o555,
        ] {
            assert!(!Stamp { mode, ..stamp() }.safe(true))
        }
        assert!(
            Stamp {
                mode: libc::S_IFDIR | 0o755,
                ..stamp()
            }
            .safe(true)
        );
        for changed in [
            Stamp {
                device: 2,
                ..stamp()
            },
            Stamp {
                inode: 18,
                ..stamp()
            },
            Stamp {
                changed: (1, 9),
                ..stamp()
            },
        ] {
            assert!(changed != original)
        }
    }
}
