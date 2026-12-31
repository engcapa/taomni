//! Protect the seed and HOME binding from unbounded reads and changes
//! between admission and use. Keep the on-disk FileIdentity compatible.
use super::{
    FileIdentity, HomeBinding, MAX_CREDENTIAL_BYTES, OrchestrationError, Path, file_identity,
    private_directory, private_file, unavailable,
};
use std::{
    fs::{File, Metadata, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};
use zeroize::Zeroizing;

pub(super) const MAX_BINDING_BYTES: usize = 64 * 1024;

fn revision(
    metadata: &Metadata,
    identity: &FileIdentity,
) -> Result<(i64, i64), OrchestrationError> {
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
        || metadata.dev() != identity.dev
        || metadata.ino() != identity.ino
        || metadata.len() != identity.bytes
        || metadata.mtime() != identity.mtime
        || metadata.mtime_nsec() != identity.mtime_nsec
    {
        return Err(unavailable());
    }
    Ok((metadata.ctime(), metadata.ctime_nsec()))
}

struct Pending<'a> {
    path: &'a Path,
    identity: &'a FileIdentity,
    changed: (i64, i64),
    file: File,
}

impl<'a> Pending<'a> {
    fn open(
        path: &'a Path,
        identity: &'a FileIdentity,
        limit: u64,
    ) -> Result<Self, OrchestrationError> {
        if identity.bytes == 0 || identity.bytes > limit {
            return Err(unavailable());
        }
        private_directory(path.parent().ok_or_else(unavailable)?)?;
        private_file(path)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| unavailable())?;
        let changed = revision(&file.metadata().map_err(|_| unavailable())?, identity)?;
        Ok(Self {
            path,
            identity,
            changed,
            file,
        })
    }

    fn finish(self) -> Result<Zeroizing<Vec<u8>>, OrchestrationError> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(self.identity.bytes as usize + 1));
        (&self.file)
            .take(self.identity.bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        private_directory(self.path.parent().ok_or_else(unavailable)?)?;
        private_file(self.path)?;
        let handle = self.file.metadata().map_err(|_| unavailable())?;
        let named = self.path.symlink_metadata().map_err(|_| unavailable())?;
        if bytes.len() as u64 != self.identity.bytes
            || revision(&handle, self.identity)? != self.changed
            || revision(&named, self.identity)? != self.changed
        {
            return Err(unavailable());
        }
        Ok(bytes)
    }
}

pub(super) fn read_seed(
    path: &Path,
    identity: &FileIdentity,
) -> Result<Zeroizing<Vec<u8>>, OrchestrationError> {
    Pending::open(path, identity, MAX_CREDENTIAL_BYTES)?.finish()
}

pub(super) fn read_binding(path: &Path) -> Result<HomeBinding, OrchestrationError> {
    let identity = file_identity(path)?;
    let bytes = Pending::open(path, &identity, MAX_BINDING_BYTES as u64)?.finish()?;
    serde_json::from_slice(&bytes).map_err(|_| unavailable())
}

#[cfg(test)]
mod tests {
    use super::super::{
        HomeContext, current_billing_identity, ensure_private_directory, prepare,
        remove_terminal_home, write_private_file,
    };
    use super::*;
    use std::fs;

    #[test]
    fn r1576_replacement_or_growth_during_a_private_read_discards_the_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("login");
        ensure_private_directory(&parent).unwrap();
        let path = parent.join("credential.json");
        for replace in [true, false] {
            write_private_file(&path, b"first").unwrap();
            let id = file_identity(&path).unwrap();
            assert_eq!(read_seed(&path, &id).unwrap().as_slice(), b"first");
            let read = Pending::open(&path, &id, MAX_CREDENTIAL_BYTES).unwrap();
            if replace {
                // A distinct inode with identical contents is still a replacement.
                write_private_file(&path, b"first").unwrap();
            } else {
                fs::write(&path, b"first plus more").unwrap();
            }
            assert!(read.finish().is_err());
            assert!(read_seed(&path, &id).is_err());
        }
    }

    #[test]
    fn r1577_reject_empty_or_oversized_credentials_and_preserve_the_inclusive_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("provider");
        ensure_private_directory(&parent).unwrap();
        let path = parent.join("auth.json");
        let size = MAX_CREDENTIAL_BYTES as usize;
        for length in [0, size, size + 1] {
            let value = vec![b'a'; length];
            write_private_file(&path, &value).unwrap();
            let id = file_identity(&path).unwrap();
            let result = read_seed(&path, &id);
            if length == size {
                assert_eq!(result.unwrap().as_slice(), value.as_slice());
            } else {
                assert!(result.is_err());
            }
        }
    }

    #[test]
    fn r1578_binding_limit_applies_before_resume_billing_or_terminal_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let program = root.join("program");
        fs::write(&program, b"fixture").unwrap();
        let mut context = HomeContext {
            profile: root,
            dispatch: "read1",
            generation: "g1",
            provider: "acp",
            program: &program,
            worktree: root,
            read_only: true,
            network: false,
            resume: false,
        };
        let home = prepare(&context).unwrap();
        context.resume = true;
        let binding = root.join("provider-bindings/read1.json");
        let billing = || current_billing_identity(root, "read1", "acp", "g1", 1);
        let mut valid = fs::read(&binding).unwrap();
        assert!(valid.len() < MAX_BINDING_BYTES);
        // Whitespace leaves the JSON and the launch unchanged. Only the
        // observed byte length should decide admission at this boundary.
        valid.resize(MAX_BINDING_BYTES, b' ');
        write_private_file(&binding, &valid).unwrap();
        assert_eq!(prepare(&context).unwrap(), home);
        assert!(billing().unwrap().is_none());
        valid.push(b' ');
        assert!(serde_json::from_slice::<HomeBinding>(&valid).is_ok());
        write_private_file(&binding, &valid).unwrap();
        assert!(prepare(&context).is_err());
        assert!(billing().is_err());
        assert!(remove_terminal_home(root, "read1").is_err());
        assert!(home.is_dir());
        assert_eq!(fs::read(&binding).unwrap(), valid);
        assert!(!root.join("provider-history").exists());
        valid.pop();
        write_private_file(&binding, &valid).unwrap();
        assert_eq!(prepare(&context).unwrap(), home);
        assert!(remove_terminal_home(root, "read1").unwrap().is_empty());
        assert!(!binding.exists());
        assert!(!home.exists());
    }
}
