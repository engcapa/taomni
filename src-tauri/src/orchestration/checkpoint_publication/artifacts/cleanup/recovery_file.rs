//! One newly allocated private output per durable owner operation. No
//! caller path, overwrite, link, deletion, execution or import. Incomplete
//! writes remain unconfirmed and are never retried by the recovery action.
use super::*;
use crate::viewer::paths::ScopedRoot;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, mkdirat, openat, statat};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};
use zeroize::Zeroizing;

const CONTENT: &str = "public.txt";
const SAFE: OFlags = OFlags::NOFOLLOW
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);
type Identity = (u64, u64, u32);

// Acquired only by flushing the original descriptors. A later observation
// of a directory and some matching bytes is never an origin witness.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Witness {
    pub seal: String,
    pub directory: String,
}

fn directory_revision(dir: &File) -> Result<String> {
    let m = metadata(dir)?;
    digest(&(
        "staged.private.directory.v1",
        dir_id(&m, true)?,
        m.uid(),
        m.gid(),
        m.nlink(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ))
}

pub(super) struct Home {
    guard: ScopedRoot,
    pinned: File,
    identity: Identity,
    pub binding: String,
}

// A host profile can be listable on older installs. The newly created
// destination and the only file inside it must be private.
fn dir_id(meta: &std::fs::Metadata, private: bool) -> Result<Identity> {
    if !meta.is_dir()
        || meta.ino() == 0
        || meta.nlink() == 0
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o7022 != 0
        || (private && meta.mode() & 0o777 != 0o700)
    {
        return Err(changed());
    }
    Ok((meta.dev(), meta.ino(), meta.mode()))
}

fn metadata(file: &File) -> Result<std::fs::Metadata> {
    file.metadata().map_err(|_| changed())
}

fn mark(file: &File, device: u64, bytes: usize) -> Result<String> {
    let m = metadata(file)?;
    if m.uid() != unsafe { libc::geteuid() }
        || !m.is_file()
        || m.dev() != device
        || m.ino() == 0
        || m.nlink() != 1
        || m.mode() & 0o7777 != 0o600
        || m.len() != bytes as u64
    {
        return Err(changed());
    }
    digest(&(
        m.dev(),
        m.ino(),
        m.mode(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ))
}

fn folder(op: &str) -> Result<String> {
    if !valid_token(op) {
        return Err(changed());
    }
    Ok(format!("recovered-stage-{op}"))
}

fn member(dir: &File) -> Result<File> {
    let mut found = false;
    for row in Dir::read_from(dir).map_err(|_| changed())? {
        let row = row.map_err(|_| changed())?;
        match row.file_name().to_bytes() {
            b"." | b".." => (),
            b"public.txt" if !found => found = true,
            _ => return Err(changed()),
        }
    }
    if !found {
        return Err(changed());
    }
    let named = statat(dir, CONTENT, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| changed())?;
    if FileType::from_raw_mode(named.st_mode) != FileType::RegularFile
        || named.st_nlink != 1
        || named.st_uid != unsafe { libc::geteuid() }
        || named.st_mode & 0o7777 != 0o600
    {
        return Err(changed());
    }
    let file = openat(dir, CONTENT, SAFE | OFlags::RDONLY, Mode::empty())
        .map(File::from)
        .map_err(|_| changed())?;
    let actual = metadata(&file)?;
    if actual.dev() != named.st_dev as u64 || actual.ino() != named.st_ino as u64 {
        return Err(changed());
    }
    Ok(file)
}

impl Home {
    pub(super) fn pin(ctx: &Context<'_>, c: &Candidate) -> Result<Self> {
        let path = ctx.service.data_dir().ok_or_else(changed)?;
        let a = c.anchor();
        if path.starts_with(a.repo) || path.starts_with(a.checkout) {
            return Err(changed());
        }
        let guard = ScopedRoot::new_exact_unix(path).map_err(|_| changed())?;
        let pinned = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW)
            .open(path)
            .map_err(|_| changed())?;
        let identity = dir_id(&metadata(&pinned)?, false)?;
        let binding = digest(&(
            "staged.private.home.v1",
            ctx.service.generation(),
            path,
            identity,
        ))?;
        let home = Self {
            guard,
            pinned,
            identity,
            binding,
        };
        home.check()?;
        Ok(home)
    }

    pub(super) fn check(&self) -> Result<()> {
        let named = self.guard.path.symlink_metadata().map_err(|_| changed())?;
        if dir_id(&named, false)? != self.identity
            || dir_id(&metadata(&self.pinned)?, false)? != self.identity
            || !self.guard.is_current_exact_unix().map_err(|_| changed())?
        {
            return Err(changed());
        }
        Ok(())
    }

    fn open(&self, op: &str) -> Result<(File, Identity)> {
        self.check()?;
        let name = folder(op)?;
        let dir: File = openat(
            &self.pinned,
            name.as_str(),
            SAFE | OFlags::RDONLY | OFlags::DIRECTORY,
            Mode::empty(),
        )
        .map(File::from)
        .map_err(|_| changed())?;
        let id = dir_id(&metadata(&dir)?, true)?;
        if id.0 != self.identity.0 {
            return Err(changed());
        }
        Ok((dir, id))
    }

    // Called only after the reservation is durable, under the final
    // authority and subscription guards. No disk flush under either lock.
    pub(super) fn create(&self, op: &str, body: &[u8]) -> Result<Created> {
        self.check()?;
        if !(1..=8192).contains(&body.len()) {
            return Err(changed());
        }
        let name = folder(op)?;
        if !self
            .guard
            .absent_leaf_exact_unix(&name)
            .map_err(|_| changed())?
        {
            return Err(changed());
        }
        mkdirat(&self.pinned, name.as_str(), Mode::RWXU).map_err(|_| changed())?;
        let (dir, id) = self.open(op)?;
        let flags = SAFE | OFlags::CREATE | OFlags::WRONLY | OFlags::EXCL;
        let mut opened: File = openat(&dir, CONTENT, flags, Mode::RUSR | Mode::WUSR)
            .map(File::from)
            .map_err(|_| changed())?;
        mark(&opened, id.0, 0)?;
        if self.open(op)?.1 != id {
            return Err(changed());
        }
        opened.write_all(body).map_err(|_| changed())?;
        let stamp = mark(&opened, id.0, body.len())?;
        let revision = directory_revision(&dir)?;
        Ok(Created {
            revision,
            dir,
            id,
            opened,
            stamp,
        })
    }

    pub(super) fn verify_witness(&self, op: &str, body: &[u8], expected: &Witness) -> Result<()> {
        let (held, id) = self.open(op)?;
        if directory_revision(&held)? != expected.directory {
            return Err(changed());
        }
        self.verify(op, body, &expected.seal)?;
        let (now, other) = self.open(op)?;
        if other != id
            || directory_revision(&held)? != expected.directory
            || directory_revision(&now)? != expected.directory
        {
            return Err(changed());
        }
        self.check()
    }

    pub(super) fn verify(&self, op: &str, body: &[u8], expected: &str) -> Result<()> {
        let (dir, id) = self.open(op)?;
        let mut file = member(&dir)?;
        let stored = mark(&file, id.0, body.len())?;
        let mut buf = Zeroizing::new(vec![0u8; body.len()]);
        file.read_exact(&mut buf).map_err(|_| changed())?;
        if file.read(&mut [0]).map_err(|_| changed())? != 0
            || buf.as_slice() != body
            || mark(&file, id.0, body.len())? != stored
            || digest(&(&self.binding, op, id, &stored))? != expected
        {
            return Err(changed());
        }
        let (again, current) = self.open(op)?;
        if current != id || mark(&member(&again)?, id.0, body.len())? != stored {
            return Err(changed());
        }
        self.check()
    }
}

pub(super) struct Created {
    revision: String,
    dir: File,
    id: Identity,
    opened: File,
    stamp: String,
}

impl Created {
    pub(super) fn flush(self, home: &Home, op: &str, body: &[u8]) -> Result<Witness> {
        self.opened.sync_all().map_err(|_| changed())?;
        self.dir.sync_all().map_err(|_| changed())?;
        home.pinned.sync_all().map_err(|_| changed())?;
        let seal = digest(&(&home.binding, op, self.id, &self.stamp))?;
        if dir_id(&metadata(&self.dir)?, true)? != self.id
            || mark(&self.opened, self.id.0, body.len())? != self.stamp
        {
            return Err(changed());
        }
        let witness = Witness {
            seal,
            directory: self.revision,
        };
        home.verify_witness(op, body, &witness)?;
        Ok(witness)
    }
}
