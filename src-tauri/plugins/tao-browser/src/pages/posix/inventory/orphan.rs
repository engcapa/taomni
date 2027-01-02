//! Old installed Linux engines held only .cef-owner. A V3 process can
//! also finish retiring its verified execution directory just before the
//! SDK exits. Neither case authorizes taking over a live or unknown owner.
use super::{LOCK, MARKER, RUNTIME, failed, file, ordinary, present};
use crate::pages::temporary::{self, linux_exit::Receipt};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

fn image(name: &[u8]) -> bool {
    let name = name.strip_suffix(b" (deleted)").unwrap_or(name);
    matches!(name, b"tao_browser" | b"taomni_browser")
}

// V2.1 launches runtime/tao_browser directly. V3 uses taomni_browser.
// Check both, including processes executing an unlinked previous version.
// A matching name alone is sufficient to refuse recovery, never to kill it.
fn inactive(proc_root: &Path) -> io::Result<()> {
    scan_until_stable(proc_root, std::thread::sleep)
}

// Linux removes exe before removing the task directory. A process may
// transiently have neither an image nor a reap receipt. Pin that exact
// task, require its disappearance, then inspect every process afresh.
// One budget covers all tasks and retries. Never skip an unknown image.
fn scan_until_stable(proc_root: &Path, mut wait: impl FnMut(Duration)) -> io::Result<()> {
    const INTERVAL: Duration = Duration::from_millis(3);
    const BUDGET: Duration = Duration::from_millis(60);
    let mut deadline = None;
    let mut remaining = 20;
    while let Some((path, task)) = scan(proc_root)? {
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + BUDGET);
        let prior = task.metadata()?;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || remaining == 0 {
                return Err(failed());
            }
            remaining -= 1;
            let current = match path.symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                other => other?,
            };
            if current.dev() != prior.dev()
                || current.ino() != prior.ino()
                || current.uid() != prior.uid()
                || !current.is_dir()
            {
                return Err(failed());
            }
            wait(INTERVAL.min(left));
        }
    }
    Ok(())
}

fn scan(proc_root: &Path) -> io::Result<Option<(PathBuf, fs::File)>> {
    for item in fs::read_dir(proc_root)? {
        let item = item?;
        if !item
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let path = item.path();
        let task = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(&path)
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !present(&path)? => continue,
            other => other?,
        };
        let prior = task.metadata()?;
        if prior.uid() != unsafe { libc::getuid() } {
            continue;
        }
        match inspect(&path) {
            Ok(()) => match path.symlink_metadata() {
                Ok(now)
                    if now.dev() == prior.dev()
                        && now.ino() == prior.ino()
                        && now.uid() == prior.uid() =>
                {
                    ()
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                _ => return Err(failed()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Some((path, task))),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

fn inspect(path: &Path) -> io::Result<()> {
    let name = fs::read(path.join("comm"))?;
    if image(name.strip_suffix(b"\n").unwrap_or(&name)) {
        return Err(failed());
    }
    match fs::read_link(path.join("exe")) {
        Ok(exe) if exe.file_name().is_some_and(|s| image(s.as_encoded_bytes())) => Err(failed()),
        Ok(_) => Ok(()),
        // Non-dumpable tasks, including the user session manager,
        // can deny readlink. Check the kernel's command line too.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let mut argv = Vec::new();
            fs::File::open(path.join("cmdline"))?
                .take(8192)
                .read_to_end(&mut argv)?;
            if argv.is_empty()
                || argv.len() == 8192
                || [
                    b"tao_browser".as_slice(),
                    b"taomni_browser",
                    b"/proc/self/exe",
                ]
                .iter()
                .any(|key| argv.windows(key.len()).any(|v| v == *key))
            {
                return Err(failed());
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn no_runtime(parent: &Path) -> io::Result<()> {
    if !ordinary(parent) || !ordinary(&parent.join("cef")) || present(&parent.join(LOCK))? {
        return Err(failed());
    }
    for item in fs::read_dir(parent)? {
        if item?
            .file_name()
            .as_encoded_bytes()
            .starts_with(RUNTIME.as_bytes())
        {
            return Err(failed());
        }
    }
    Ok(())
}

fn recover_with(parent: &Path, census: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let private = parent
        .parent()
        .is_some_and(|p| p.ends_with(temporary::VOLATILE));
    let limit = if private { 1024 } else { 36 };
    let marker = parent.join(MARKER);
    let mut owner = file(&marker, limit)?;
    owner.try_lock().map_err(|_| failed())?;
    let before = owner.metadata()?;
    let mut contents = Vec::new();
    (&mut owner).take(limit + 1).read_to_end(&mut contents)?;
    let (token, sealed) = contents.split_at_checked(36).ok_or_else(failed)?;
    let nonce = Uuid::try_parse_ascii(token).map_err(|_| failed())?;
    if nonce.get_version() != Some(uuid::Version::Random)
        || nonce.get_variant() != uuid::Variant::RFC4122
        || nonce.to_string().as_bytes() != token
        || before.uid() != unsafe { libc::getuid() }
        || (private && sealed.is_empty())
        || contents.len() as u64 > limit
    {
        return Err(failed());
    }
    let verify = || {
        no_runtime(parent)?;
        private
            .then(|| Receipt::verify(parent, &owner, nonce, sealed))
            .transpose()
    };
    let receipt = verify()?;
    census()?;
    if receipt != verify()? {
        return Err(failed());
    }
    let mut recheck = file(&marker, limit)?;
    let after = recheck.metadata()?;
    let mut bytes = Vec::new();
    (&mut recheck).take(limit + 1).read_to_end(&mut bytes)?;
    if before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.uid() != after.uid()
        || before.mode() != after.mode()
        || bytes != contents
    {
        return Err(failed());
    }
    fs::remove_file(marker)?;
    if let Some(receipt) = receipt {
        receipt.clean(parent)?;
    }
    Ok(())
}

pub(super) fn recover(parent: &Path) -> io::Result<()> {
    recover_with(parent, || inactive(Path::new("/proc")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_legacy_marker_requires_an_empty_census_and_preserves_the_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let marker = base.join(MARKER);
        fs::create_dir(base.join("cef")).unwrap();
        fs::write(base.join("cef/state"), b"preserve").unwrap();
        fs::write(&marker, Uuid::new_v4().to_string()).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
        let owner = file(&marker, 36).unwrap();
        owner.try_lock().unwrap();
        assert!(recover_with(&base, || Ok(())).is_err());
        drop(owner);
        assert!(recover_with(&base, || Err(failed())).is_err());
        let runtime = base.join(format!("{RUNTIME}{}", Uuid::new_v4()));
        fs::create_dir(&runtime).unwrap();
        assert!(recover_with(&base, || Ok(())).is_err());
        fs::remove_dir(runtime).unwrap();
        assert!(
            recover_with(&base, || {
                fs::rename(&marker, base.join("prior"))?;
                fs::copy(base.join("prior"), &marker)?;
                Ok(())
            })
            .is_err()
        );
        assert!(marker.exists());
        recover_with(&base, || Ok(())).unwrap();
        assert!(!marker.exists());
        assert_eq!(fs::read(base.join("cef/state")).unwrap(), b"preserve");
    }

    #[test]
    fn an_installed_or_deleted_engine_blocks_takeover_even_after_renaming_its_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let task = tmp.path().join("101");
        fs::create_dir(&task).unwrap();
        fs::write(task.join("comm"), b"Worker\n").unwrap();
        assert!(inactive(tmp.path()).is_err());
        for path in [
            "/legacy/runtime/tao_browser",
            "/tmp/taomni_browser (deleted)",
        ] {
            std::os::unix::fs::symlink(path, task.join("exe")).unwrap();
            assert!(inactive(tmp.path()).is_err());
            fs::remove_file(task.join("exe")).unwrap();
        }
        std::os::unix::fs::symlink("/usr/bin/other", task.join("exe")).unwrap();
        assert!(inactive(tmp.path()).is_ok());
        fs::write(task.join("comm"), b"tao_browser\n").unwrap();
        assert!(inactive(tmp.path()).is_err());
    }
}

#[cfg(test)]
mod private_tests;
