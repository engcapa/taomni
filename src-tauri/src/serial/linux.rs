//! Linux sysfs inventory. All names originate from a pinned kernel directory.
//! Never open a tty, inspect payloads or invoke a serial client.
use super::{
    Failure, Inventory, LIMIT,
    registry::{Identity, Port, Result, Snapshot, Witness, device_number, physical},
};
use rustix::fs::{CWD, Dir, Mode, OFlags, ResolveFlags, openat2, readlinkat};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
};

const ENTRY_LIMIT: usize = 1024;
enum Type {
    Directory,
    Attribute,
    Link,
}

fn check(live: &dyn Fn() -> bool) -> Result<()> {
    live().then_some(()).ok_or(Failure::Revoked)
}

fn identity(file: &File, role: Type, mount: Option<u64>) -> Result<Identity> {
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
fn link(parent: &File, name: &str, mount: u64) -> Result<(File, Identity, Vec<u8>)> {
    let fd = descendant(parent, name, OFlags::PATH)?;
    let mark = identity(&fd, Type::Link, Some(mount))?;
    let value = readlinkat(&fd, "", Vec::new()).map_err(|_| Failure::Changed)?;
    if value.as_bytes().len() > 1024 {
        return Err(Failure::Limit);
    }
    Ok((fd, mark, value.into_bytes()))
}

struct Roots {
    sys: File,
    tty: File,
    map: File,
    marks: [Identity; 3],
}
impl Roots {
    fn open() -> Result<Self> {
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
        let tty = descendant(&sys, "class/tty", OFlags::RDONLY | OFlags::DIRECTORY)
            .map_err(|_| Failure::Unavailable)?;
        let map = descendant(&sys, "dev/char", OFlags::PATH | OFlags::DIRECTORY)
            .map_err(|_| Failure::Unavailable)?;
        let marks = [
            root,
            identity(&tty, Type::Directory, Some(root.fs))?,
            identity(&map, Type::Directory, Some(root.fs))?,
        ];
        Ok(Self {
            sys,
            tty,
            map,
            marks,
        })
    }

    fn ports(&self, live: &dyn Fn() -> bool) -> Result<BTreeSet<Port>> {
        let mut ports = BTreeSet::new();
        let mut visited = 0;
        for entry in Dir::read_from(&self.tty).map_err(|_| Failure::Unavailable)? {
            let entry = entry.map_err(|_| Failure::Changed)?;
            let name = entry.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            visited += 1;
            if visited > ENTRY_LIMIT {
                return Err(Failure::Limit);
            }
            if visited % 16 == 1 {
                check(live)?;
            }
            if let Some(port) = Port::parse(name)? {
                if !ports.insert(port) {
                    return Err(Failure::Changed);
                }
                if ports.len() > LIMIT {
                    return Err(Failure::Limit);
                }
            }
        }
        if visited == 0 {
            return Err(Failure::Unavailable);
        }
        Ok(ports)
    }

    fn witness(
        &self,
        port: Port,
        live: &dyn Fn() -> bool,
        pins: &mut Vec<File>,
    ) -> Result<Witness> {
        let name = port.name();
        let mount = self.marks[0].fs;
        let (class, class_link, route) = link(&self.tty, &name, mount)?;
        let physical = physical(&route, &name)?;
        let object = descendant(&self.sys, physical, OFlags::PATH | OFlags::DIRECTORY)?;
        let target = identity(&object, Type::Directory, Some(mount))?;
        // This fixed sysfs dev attribute is the only regular file read.
        // Never resolve a /dev path or attempt to open the registered device.
        check(live)?;
        let dev = descendant(
            &object,
            "dev",
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY,
        )?;
        let dev_file = identity(&dev, Type::Attribute, Some(mount))?;
        let mut bytes = Vec::with_capacity(32);
        (&dev)
            .take(32)
            .read_to_end(&mut bytes)
            .map_err(|_| Failure::Changed)?;
        let node = device_number(&bytes)?;
        let key = format!("{}:{}", node.0, node.1);
        let (peer, device_link, other) = link(&self.map, &key, mount)?;
        if route != other
            || identity(&object, Type::Directory, Some(mount))? != target
            || identity(&dev, Type::Attribute, Some(mount))? != dev_file
            || identity(&class, Type::Link, Some(mount))? != class_link
            || identity(&peer, Type::Link, Some(mount))? != device_link
        {
            return Err(Failure::Changed);
        }
        let route = Sha256::digest(&route).into();
        pins.extend([class, object, dev, peer]);
        Ok(Witness {
            node,
            route,
            class_link,
            target,
            dev_file,
            device_link,
        })
    }
}

struct Observed {
    source: Snapshot,
    // Keep inode identities live until the second, independent walk finishes.
    _roots: Roots,
    _pins: Vec<File>,
}

fn observe(live: &dyn Fn() -> bool) -> Result<Observed> {
    check(live)?;
    let root = Roots::open()?;
    let mut source = Snapshot::new(root.marks);
    let mut pins = Vec::new();
    for port in root.ports(live)? {
        check(live)?;
        source.insert(port, root.witness(port, live, &mut pins)?)?;
    }
    check(live)?;
    if Roots::open()?.marks != root.marks {
        return Err(Failure::Changed);
    }
    Ok(Observed {
        source,
        _roots: root,
        _pins: pins,
    })
}

pub(super) fn read(live: &dyn Fn() -> bool) -> Result<Inventory> {
    let first = observe(live)?;
    let second = observe(live)?;
    first.source.stable(&second.source, live)
}
