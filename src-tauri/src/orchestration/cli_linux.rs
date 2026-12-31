//! Linux release readiness. Probe the selected sibling without executing it.
//! This is a point-in-time check, never proof of a signature or authorization.
use super::{CliBinaryResolution, CliReview};
use rustix::fs::{
    Access, AtFlags, Mode, OFlags, StatVfsMountFlags, accessat, fstatvfs, open, openat,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    os::unix::fs::MetadataExt,
    path::Path,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Problem {
    NoExec,
    Access,
    Unsafe,
    Changed,
    Unknown,
}

impl Problem {
    fn label(self) -> &'static str {
        match self {
            Self::NoExec => "noExec",
            Self::Access => "access",
            Self::Unsafe => "unsafe",
            Self::Changed => "changed",
            Self::Unknown => "unknown",
        }
    }
}

type Result<T> = std::result::Result<T, Problem>;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Node {
    device: u64,
    inode: u64,
    mode: u32,
    uid: u32,
    gid: u32,
    size: u64,
    links: u64,
    changed: (i64, i64),
}

impl From<Metadata> for Node {
    fn from(m: Metadata) -> Node {
        Node {
            device: m.dev(),
            inode: m.ino(),
            mode: m.mode(),
            uid: m.uid(),
            gid: m.gid(),
            size: m.len(),
            links: m.nlink(),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Identity {
    directory: Node,
    file: Node,
}

impl Identity {
    pub(super) fn matches_file(&self, opened: &Metadata) -> bool {
        self.file == Node::from(opened.clone())
    }

    pub(super) fn size(&self) -> u64 {
        self.file.size
    }

    fn verify(&self, uid: u32) -> Result<()> {
        let owner = |node: &Node| node.uid == uid || node.uid == 0;
        if self.directory.mode & libc::S_IFMT != libc::S_IFDIR
            || self.directory.mode & 0o022 != 0
            || !owner(&self.directory)
            || self.file.mode & libc::S_IFMT != libc::S_IFREG
            || self.file.mode & 0o6022 != 0
            || !owner(&self.file)
            || self.file.links != 1
            || self.file.size == 0
            || self.file.size > 256 * 1024 * 1024
        {
            return Err(Problem::Unsafe);
        }
        Ok(())
    }

    fn ready(&self, flags: StatVfsMountFlags, access: rustix::io::Result<()>) -> Result<()> {
        if flags.contains(StatVfsMountFlags::NOEXEC) {
            return Err(Problem::NoExec);
        }
        if self.file.mode & 0o111 == 0 || access == Err(rustix::io::Errno::ACCESS) {
            return Err(Problem::Access);
        }
        access.map_err(|_| Problem::Unknown)
    }
}

fn examine(path: &Path) -> Result<(Identity, File)> {
    let dir = path.parent().ok_or(Problem::Unsafe)?;
    if !path.is_absolute()
        || path.file_name().and_then(|s| s.to_str()) != Some("taomni-cli")
        || dir.canonicalize().map_err(|_| Problem::Unknown)? != dir
    {
        return Err(Problem::Unsafe);
    }
    let flags = OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let directory: File = open(dir, flags | OFlags::DIRECTORY, Mode::empty())
        .map_err(|_| Problem::Unknown)?
        .into();
    let file: File = openat(&directory, "taomni-cli", flags, Mode::empty())
        .map_err(|_| Problem::Unknown)?
        .into();
    let identity = Identity {
        directory: directory.metadata().map_err(|_| Problem::Unknown)?.into(),
        file: file.metadata().map_err(|_| Problem::Unknown)?.into(),
    };
    Ok((identity, file))
}

pub(super) fn inspect(path: &Path) -> Result<Identity> {
    let (identity, file) = examine(path)?;
    // SAFETY: geteuid takes no arguments and has no failure return.
    identity.verify(unsafe { libc::geteuid() })?;
    let flags = fstatvfs(&file).map_err(|_| Problem::Unknown)?.f_flag;
    let access = accessat(
        &file,
        "",
        Access::EXEC_OK,
        AtFlags::EACCESS | AtFlags::EMPTY_PATH,
    );
    identity.ready(flags, access)?;
    if examine(path)?.0 != identity {
        return Err(Problem::Changed);
    }
    Ok(identity)
}

pub(super) fn observation(
    exe: &Path,
    cli: Option<&CliBinaryResolution>,
) -> Option<Result<Identity>> {
    if let Some(cli) = cli {
        return Some(inspect(&cli.path));
    }
    match exe.with_file_name("taomni-cli").symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(Err(Problem::Unknown)),
        Ok(_) => Some(Err(Problem::Unsafe)),
    }
}

// A blocked target must not be copied or installed. Existing verified
// ownership can still authorize removing an obsolete shortcut.
pub(super) fn review(
    dir: &Path,
    cli: Option<&CliBinaryResolution>,
    generation: &str,
    epoch: u64,
    observed: Result<Identity>,
) -> CliReview {
    let mut reply = super::review(dir, cli.filter(|_| observed.is_ok()), generation, epoch);
    reply.revision = hex::encode(Sha256::digest(format!("{}:{observed:?}", reply.revision)));
    match observed {
        Ok(identity) => reply.identity = Some(identity),
        Err(issue) => reply.execution_issue = Some(issue.label()),
    }
    reply
}

#[cfg(test)]
#[path = "cli_linux_tests.rs"]
mod tests;
