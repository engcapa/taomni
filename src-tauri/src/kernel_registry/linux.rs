//! Requests cannot supply flags, a root, an attribute name or an executable.
//! Only the kernel-provided class link target may contribute path components.
use super::{Failure, Family, Identity, Result, physical};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2, readlinkat};
use std::{
    fs::File,
    io::Read,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
};

#[derive(Clone, Copy)]
pub(crate) enum Type {
    Directory,
    Attribute,
    Link,
    Flags,
}

pub(crate) fn check(live: &dyn Fn() -> bool) -> Result<()> {
    live().then_some(()).ok_or(Failure::Revoked)
}

pub(crate) fn identity(file: &File, role: Type, mount: Option<u64>) -> Result<Identity> {
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: fstatfs borrows this live fd. Only a successful call
    // initializes its output, and short-circuiting guards the read.
    if unsafe { libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) } != 0
        || unsafe { info.assume_init() }.f_type != libc::SYSFS_MAGIC
    {
        return Err(Failure::Unavailable);
    }
    let m = file.metadata().map_err(|_| Failure::Changed)?;
    let ok = match role {
        Type::Directory => m.is_dir() && m.mode() & 0o022 == 0,
        Type::Attribute => m.is_file() && m.nlink() == 1 && m.mode() & 0o222 == 0,
        // Linux exposes flags as writable by root. It is always opened
        // O_RDONLY and is never accepted with group or other write access.
        Type::Flags => m.is_file() && m.nlink() == 1 && m.mode() & 0o022 == 0,
        Type::Link => m.file_type().is_symlink() && m.nlink() == 1,
    };
    if !ok || m.uid() != 0 || m.ino() == 0 || mount.is_some_and(|device| device != m.dev()) {
        return Err(Failure::Changed);
    }
    Ok(Identity {
        fs: m.dev(),
        inode: m.ino(),
        changed: m.ctime(),
        nanos: m.ctime_nsec(),
    })
}

fn descendant(parent: &File, name: &str, flags: OFlags) -> Result<File> {
    let resolve = ResolveFlags::NO_MAGICLINKS
        | ResolveFlags::NO_XDEV
        | ResolveFlags::NO_SYMLINKS
        | ResolveFlags::BENEATH;
    openat2(
        parent,
        name,
        flags | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
        resolve,
    )
    .map(File::from)
    .map_err(|_| Failure::Changed)
}

// O_PATH | O_NOFOLLOW addresses the link itself. Read the pinned link by
// empty pathname, never following it through the caller's namespace.
pub(crate) fn link(parent: &File, name: &str, mount: u64) -> Result<(File, Identity, Vec<u8>)> {
    if name.is_empty()
        || name.len() > 32
        || matches!(name, "." | "..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err(Failure::Changed);
    }
    let fd = descendant(parent, name, OFlags::PATH)?;
    let mark = identity(&fd, Type::Link, Some(mount))?;
    let value = readlinkat(&fd, "", Vec::new()).map_err(|_| Failure::Changed)?;
    if value.as_bytes().len() > 1024 {
        return Err(Failure::Limit);
    }
    Ok((fd, mark, value.into_bytes()))
}

pub(crate) fn system() -> Result<(File, Identity)> {
    // /sys is itself a mount. NO_XDEV is applied below this validated root.
    let sys = File::from(
        openat2(
            CWD,
            "/sys",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_MAGICLINKS | ResolveFlags::NO_SYMLINKS,
        )
        .map_err(|_| Failure::Unavailable)?,
    );
    let root = identity(&sys, Type::Directory, None)?;
    Ok((sys, root))
}

pub(crate) enum Branch {
    Tty,
    DeviceNumbers,
    Network,
}

pub(crate) fn branch(system: &File, which: Branch) -> Result<File> {
    let (name, flags) = match which {
        Branch::Tty => ("class/tty", OFlags::RDONLY),
        Branch::DeviceNumbers => ("dev/char", OFlags::PATH),
        Branch::Network => ("class/net", OFlags::RDONLY),
    };
    descendant(system, name, flags | OFlags::DIRECTORY).map_err(|_| Failure::Unavailable)
}

pub(crate) fn device(system: &File, link: &[u8], label: &str, family: Family) -> Result<File> {
    let path = physical(link, label, family)?;
    descendant(system, path, OFlags::PATH | OFlags::DIRECTORY)
}

pub(crate) enum Attribute {
    DeviceNumberPair,
    InterfaceIndex,
    HardwareType,
    Flags,
    OperationalState,
}

pub(crate) fn attribute(
    parent: &File,
    attr: Attribute,
    mount: u64,
) -> Result<(File, Identity, Vec<u8>)> {
    let (name, role) = match attr {
        Attribute::DeviceNumberPair => ("dev", Type::Attribute),
        Attribute::InterfaceIndex => ("ifindex", Type::Attribute),
        Attribute::HardwareType => ("type", Type::Attribute),
        Attribute::Flags => ("flags", Type::Flags),
        Attribute::OperationalState => ("operstate", Type::Attribute),
    };
    let fd = descendant(
        parent,
        name,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY,
    )?;
    let mark = identity(&fd, role, Some(mount))?;
    let mut bytes = Vec::with_capacity(32);
    (&fd)
        .take(32)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Changed)?;
    if bytes.len() >= 32 || identity(&fd, role, Some(mount))? != mark {
        return Err(Failure::Changed);
    }
    Ok((fd, mark, bytes))
}
