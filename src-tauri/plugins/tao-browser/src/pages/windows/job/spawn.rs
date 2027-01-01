//! The native installer supplies a live file handle for the verified image.
//! No executable selector, command line or environment is accepted over IPC.
use super::{Channels, Job, failed, pipes::Server, trust};
use crate::{
    pages::contexts::same,
    store::{redirected, unique},
};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_SHARE_READ, GetFinalPathNameByHandleW},
    System::{
        SystemInformation::GetWindowsDirectoryW,
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            PROCESS_INFORMATION, PROCESS_NAME_WIN32, QueryFullProcessImageNameW, ResumeThread,
            STARTUPINFOW, TerminateProcess, WaitForSingleObject,
        },
    },
};

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut words: Vec<_> = value.encode_wide().collect();
    if words.is_empty() || words.contains(&0) || words.len() >= 32767 {
        return Err(failed());
    }
    words.push(0);
    Ok(words)
}

fn bounded(words: &[u16], size: u32) -> io::Result<PathBuf> {
    if size == 0 || size as usize >= words.len() {
        return Err(failed());
    }
    Ok(OsString::from_wide(&words[..size as usize]).into())
}

// CEF's GPU program comparison accepts only local drive-letter paths.
// Rust canonical paths and GetFinalPathNameByHandleW carry a verbatim prefix.
// Require an exact round trip before using Win32's regular path semantics.
pub(in crate::pages::windows) fn local_name(canonical: &Path) -> io::Result<PathBuf> {
    use std::path::{Component, Prefix};
    if !canonical.is_absolute()
        || !matches!(canonical.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::VerbatimDisk(_)))
    {
        return Err(failed());
    }
    let name: Vec<_> = canonical.as_os_str().encode_wide().skip(4).collect();
    if name.len() >= 260 || name.contains(&0) || name.contains(&(b'"' as u16)) {
        return Err(failed());
    }
    let local = PathBuf::from(OsString::from_wide(&name));
    if !local.is_absolute() || local.canonicalize()?.as_os_str() != canonical.as_os_str() {
        return Err(failed());
    }
    Ok(local)
}

fn environment(work: &Path, control: &Server, data: &Server) -> io::Result<Vec<u16>> {
    let mut words = [0u16; 512];
    // SAFETY: the writable buffer has the indicated capacity.
    let count = unsafe { GetWindowsDirectoryW(words.as_mut_ptr(), words.len() as u32) };
    let windows = bounded(&words, count)?;
    if !windows.is_absolute()
        || !work.is_absolute()
        || work.canonicalize()? != work
        || redirected(&fs::symlink_metadata(work)?)
        || !work.is_dir()
        || fs::read_dir(work)?.next().is_some()
    {
        return Err(failed());
    }
    let mut env = BTreeMap::from([
        ("PATH", windows.join("System32")),
        ("SYSTEMROOT", windows.clone()),
        ("TAOMNI_BROWSER_CONTROL", PathBuf::from(&control.nonce)),
        ("TAOMNI_BROWSER_DATA", PathBuf::from(&data.nonce)),
        ("WINDIR", windows),
    ]);
    for (key, relative) in [
        ("LOCALAPPDATA", "local"),
        ("APPDATA", "roaming"),
        ("USERPROFILE", "user"),
        ("TEMP", "temp"),
        ("TMP", "temp"),
        ("SYSTEMDRIVE", "drive"),
        ("PROGRAMDATA", "drive/ProgramData"),
        ("ALLUSERSPROFILE", "drive/ProgramData"),
    ] {
        let path = work.join(relative);
        if let Err(e) = fs::create_dir(&path)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        if !path.is_dir()
            || path.canonicalize()? != path
            || redirected(&fs::symlink_metadata(&path)?)
        {
            return Err(failed());
        }
        env.insert(key, local_name(&path)?);
    }
    let mut result = Vec::new();
    for (key, value) in env {
        result.extend(key.encode_utf16());
        result.push(b'=' as u16);
        result.extend(wide(value.as_os_str())?);
    }
    result.push(0);
    Ok(result)
}

struct Pinned {
    path: PathBuf,
    held: File,
}

fn pin(image: &File) -> io::Result<Pinned> {
    let mut words = vec![0u16; 32768];
    // SAFETY: the handle is borrowed and the output is sized in wchar_t units.
    let size = unsafe {
        GetFinalPathNameByHandleW(
            image.as_raw_handle(),
            words.as_mut_ptr(),
            words.len() as u32,
            0,
        )
    };
    let path = bounded(&words, size)?;
    if !path.is_absolute()
        || path.extension() != Some(OsStr::new("exe"))
        || path.canonicalize()? != path
        || redirected(&fs::symlink_metadata(&path)?)
    {
        return Err(failed());
    }
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)?;
    if !held.metadata()?.is_file() || !unique(&held) || !same(image, &held)? {
        return Err(failed());
    }
    Ok(Pinned {
        path: local_name(&path)?,
        held,
    })
}

fn matches_process(process: &OwnedHandle, image: &File) -> io::Result<()> {
    let mut words = vec![0u16; 32768];
    let mut size = words.len() as u32;
    // SAFETY: the handle is borrowed, and both output buffers are writable.
    if unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            words.as_mut_ptr(),
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let opened = File::open(bounded(&words, size)?)?;
    if !unique(&opened) || !same(image, &opened)? {
        return Err(failed());
    }
    Ok(())
}

impl Job {
    /// The installer retains the immutable, signed distribution through exit.
    /// Work is a dedicated, fresh directory separate from the cache and image.
    pub fn launch(&mut self, verified: &File, work: &Path) -> io::Result<Channels> {
        let image = pin(verified)?;
        trust::verify(&image.path, &image.held)?;
        self.start(image, work, false)
    }

    // Only a complete runtime tied to the installed host may take this path.
    // A caller-supplied File still needs independent Authenticode trust.
    pub(in crate::pages::windows) fn launch_installed(
        &mut self,
        runtime: &crate::pages::windows::installed::Runtime,
    ) -> io::Result<Channels> {
        let verified = runtime.recheck()?;
        let image = pin(verified)?;
        self.start(image, runtime.work(), false)
    }

    // Unit tests can start only their own executable. The production launch
    // method above has the same mandatory signature check in every build.
    #[cfg(test)]
    pub(in crate::pages::windows) fn launch_test_peer(
        &mut self,
        work: &Path,
    ) -> io::Result<Channels> {
        let peer = File::open(std::env::current_exe()?)?;
        self.start(pin(&peer)?, work, true)
    }

    fn start(&mut self, image: Pinned, work: &Path, _test_peer: bool) -> io::Result<Channels> {
        if self.browser.is_some() {
            return Err(failed());
        }
        let Pinned { path, held } = image;
        let canonical = path.canonicalize()?;
        if work.starts_with(canonical.parent().ok_or_else(failed)?) || canonical.starts_with(work) {
            return Err(failed());
        }
        let control = Server::create()?;
        let data = Server::create()?;
        let env = environment(work, &control, &data)?;
        if !same(&held, &File::open(&path)?)? {
            return Err(failed());
        }
        let image = wide(path.as_os_str())?;
        let mut line = OsString::from("\"");
        line.push(&path);
        line.push("\"");
        #[cfg(test)]
        if _test_peer {
            line.push(" --exact pages::windows::integration::child --test-threads=1");
        }
        let mut command = wide(&line)?;
        let cwd = wide(local_name(work)?.as_os_str())?;
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: NUL-terminated strings, a private double-NUL environment,
        // writable command line and output. No handles inherited, no shell.
        if unsafe {
            CreateProcessW(
                image.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &startup,
                &mut info,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful creation yields two new, independent handles.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        let result = (|| {
            self.enroll(process.try_clone()?)?;
            if self.pid() != Some(info.dwProcessId) {
                return Err(failed());
            }
            matches_process(&process, &held)?;
            // SAFETY: only the primary thread returned by our suspended launch.
            if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
                return Err(failed());
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            Ok(Channels {
                control: control.bind(self, deadline)?,
                session: data.bind(self, deadline)?,
                pid: info.dwProcessId,
            })
        })();
        if result.is_err() {
            // SAFETY: covers failure before assignment too. The outer owner
            // separately confirms that the entire job has reached zero.
            unsafe {
                TerminateProcess(process.as_raw_handle(), 1);
                WaitForSingleObject(process.as_raw_handle(), 3000);
            }
        }
        result
    }
}
