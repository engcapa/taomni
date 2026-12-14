use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
#[path = "termination_unix.rs"]
mod termination;

const CLOSE_RANGE_CLOEXEC: u32 = 1 << 2;
/// Only fall back to linear scanning when `/proc/self/fd` is unavailable AND the
/// entire `RLIMIT_NOFILE` space is provably small enough to inspect completely.
const SAFE_FALLBACK_NOFILE_SCAN_LIMIT: libc::rlim_t = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FdSanitizeMode {
    SetCloexec,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseRangeOutcome {
    Ok,
    UnsupportedOrDenied(libc::c_int),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SanitizeError {
    RestrictedProcAndLargeNofile {
        close_range_errno: libc::c_int,
        proc_errno: libc::c_int,
    },
    FdOpFailed(libc::c_int),
}

impl SanitizeError {
    fn to_io_error(self) -> io::Error {
        match self {
            SanitizeError::RestrictedProcAndLargeNofile { proc_errno, .. } => {
                io::Error::from_raw_os_error(if proc_errno != 0 {
                    proc_errno
                } else {
                    libc::EPERM
                })
            }
            SanitizeError::FdOpFailed(errno) => io::Error::from_raw_os_error(errno),
        }
    }
}

/// Async-signal-safe parser for non-negative decimal FD names inside `/proc/self/fd`.
fn parse_ascii_fd(bytes: &[u8]) -> Option<libc::c_int> {
    if bytes.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
        if value > i64::from(libc::c_int::MAX) {
            return None;
        }
    }
    Some(value as libc::c_int)
}

/// Async-signal-safe `close_range` fast path distinguishing kernel absence (`ENOSYS`),
/// unsupported flags (`EINVAL`), and seccomp/permission denial (`EPERM`).
unsafe fn try_close_range_fast(min_fd: libc::c_int, mode: FdSanitizeMode) -> CloseRangeOutcome {
    let flags = match mode {
        FdSanitizeMode::SetCloexec => CLOSE_RANGE_CLOEXEC,
        FdSanitizeMode::Close => 0u32,
    };
    let rc = unsafe { libc::syscall(libc::SYS_close_range, min_fd as u32, u32::MAX, flags) };
    if rc == 0 {
        return CloseRangeOutcome::Ok;
    }
    let errno = io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(libc::ENOSYS);
    CloseRangeOutcome::UnsupportedOrDenied(errno)
}

/// Async-signal-safe single-FD sanitizer (no allocations, no locks).
unsafe fn sanitize_single_fd(fd: libc::c_int, mode: FdSanitizeMode) -> Result<(), libc::c_int> {
    match mode {
        FdSanitizeMode::SetCloexec => {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            if flags == -1 {
                let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
                return if err == libc::EBADF { Ok(()) } else { Err(err) };
            }
            if (flags & libc::FD_CLOEXEC) == 0
                && unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1
            {
                let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
                return if err == libc::EBADF { Ok(()) } else { Err(err) };
            }
            Ok(())
        }
        FdSanitizeMode::Close => {
            let rc = unsafe { libc::close(fd) };
            if rc == 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EBADF || err == libc::EINTR {
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

/// Async-signal-safe `/proc/self/fd` enumeration via `open` + `SYS_getdents64` using a
/// fixed stack buffer (zero heap allocation, zero Rust locks). Covers sparse high FDs
/// and skips the enumeration directory FD itself.
unsafe fn enumerate_proc_self_fd_raw<F>(mut visit: F) -> Result<(), libc::c_int>
where
    F: FnMut(libc::c_int) -> Result<(), libc::c_int>,
{
    let dir_fd = unsafe {
        libc::open(
            c"/proc/self/fd".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if dir_fd < 0 {
        return Err(io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::ENOENT));
    }

    let mut buf = [0u8; 4096];
    let mut op_error: Option<libc::c_int> = None;

    loop {
        let nread = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                dir_fd as libc::c_long,
                buf.as_mut_ptr(),
                buf.len(),
            )
        };
        if nread < 0 {
            let err = io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO);
            if err == libc::EINTR {
                continue;
            }
            op_error = Some(err);
            break;
        }
        if nread == 0 {
            break;
        }

        let total = nread as usize;
        let mut offset = 0usize;
        while offset + 19 <= total {
            let reclen = u16::from_ne_bytes([buf[offset + 16], buf[offset + 17]]) as usize;
            if reclen < 19 || offset + reclen > total {
                break;
            }
            let name_slice = &buf[offset + 19..offset + reclen];
            let name_len = name_slice
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(name_slice.len());
            if let Some(fd) = parse_ascii_fd(&name_slice[..name_len])
                && fd != dir_fd
                && let Err(err) = visit(fd)
            {
                op_error = Some(err);
                break;
            }
            offset += reclen;
        }
        if op_error.is_some() {
            break;
        }
    }

    unsafe { libc::close(dir_fd) };
    match op_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn sanitize_fds_with<Fast, EnumFds, Apply>(
    min_fd: libc::c_int,
    descriptor_limit: libc::rlim_t,
    mode: FdSanitizeMode,
    try_fast: Fast,
    enumerate_open: EnumFds,
    mut apply_fd: Apply,
) -> Result<(), SanitizeError>
where
    Fast: FnOnce(libc::c_int, FdSanitizeMode) -> CloseRangeOutcome,
    EnumFds:
        FnOnce(&mut dyn FnMut(libc::c_int) -> Result<(), libc::c_int>) -> Result<(), libc::c_int>,
    Apply: FnMut(libc::c_int, FdSanitizeMode) -> Result<(), libc::c_int>,
{
    let close_range_errno = match try_fast(min_fd, mode) {
        CloseRangeOutcome::Ok => return Ok(()),
        CloseRangeOutcome::UnsupportedOrDenied(errno) => errno,
    };

    let mut apply_cb = |fd: libc::c_int| -> Result<(), libc::c_int> {
        if fd >= min_fd {
            apply_fd(fd, mode)?;
        }
        Ok(())
    };
    match enumerate_open(&mut apply_cb) {
        Ok(()) => Ok(()),
        Err(proc_errno) => {
            if descriptor_limit <= SAFE_FALLBACK_NOFILE_SCAN_LIMIT {
                let cap = descriptor_limit.min(libc::c_int::MAX as libc::rlim_t) as libc::c_int;
                for fd in min_fd..cap {
                    apply_fd(fd, mode).map_err(SanitizeError::FdOpFailed)?;
                }
                Ok(())
            } else {
                Err(SanitizeError::RestrictedProcAndLargeNofile {
                    close_range_errno,
                    proc_errno,
                })
            }
        }
    }
}

/// Async-signal-safe inherited-FD sanitizer for `pre_exec` and forked watchdog.
unsafe fn sanitize_inherited_fds(
    min_fd: libc::c_int,
    descriptor_limit: libc::rlim_t,
    mode: FdSanitizeMode,
) -> Result<(), SanitizeError> {
    sanitize_fds_with(
        min_fd,
        descriptor_limit,
        mode,
        |first, m| unsafe { try_close_range_fast(first, m) },
        |visit| unsafe { enumerate_proc_self_fd_raw(visit) },
        |fd, m| unsafe { sanitize_single_fd(fd, m) },
    )
}

/// The write end belongs only to the core. A tiny watchdog in the host's
/// process group waits for EOF and kills that group if the core disappears.
/// Keeping the watchdog in the group also reserves its ID until cleanup, so a
/// reaped leader's PID cannot redirect cleanup to a later, unrelated group.
#[derive(Debug)]
pub(crate) struct ProcessContainment {
    owner: Option<OwnedFd>,
    reader: Option<OwnedFd>,
    process_group: Option<libc::pid_t>,
    terminating: bool,
}

impl ProcessContainment {
    pub(crate) fn prepare(command: &mut Command) -> io::Result<Self> {
        let mut descriptors = [-1; 2];
        // CLOEXEC is set before spawning, preventing unrelated concurrent
        // execs from retaining the core's ownership handle.
        let result = unsafe { libc::pipe2(descriptors.as_mut_ptr(), libc::O_CLOEXEC) };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        let reader = unsafe { OwnedFd::from_raw_fd(descriptors[0]) };
        let owner = unsafe { OwnedFd::from_raw_fd(descriptors[1]) };
        let core_pid = unsafe { libc::getpid() };
        let mut limit = std::mem::MaybeUninit::<libc::rlimit>::uninit();
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, limit.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor_limit = unsafe { limit.assume_init() }.rlim_cur;
        let reader_fd = reader.as_raw_fd();
        let owner_fd = owner.as_raw_fd();
        let executable = super::watchdog_unix::prepare_executable();
        // Only async-signal-safe libc operations run after fork. When watchdog
        // re-exec is enabled, execv replaces the forked image so the watchdog
        // drops the parent's CoW address space; otherwise the inline monitor runs.
        unsafe {
            command.pre_exec(move || {
                libc::close(owner_fd);
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != core_pid {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                let group = libc::getpid();
                let exec_ptr = executable.as_deref().map(std::ffi::CStr::as_ptr);
                match libc::fork() {
                    -1 => return Err(io::Error::last_os_error()),
                    0 => watchdog(reader_fd, group, descriptor_limit, exec_ptr),
                    _ => {
                        libc::close(reader_fd);
                        // Prevent parent WebKitGTK/Pango non-CLOEXEC descriptors
                        // (/proc/meminfo, /proc/<pid>/cgroup, font files) from
                        // leaking across exec into plugin hosts while preserving
                        // Rust's own CLOEXEC exec-error pipe.
                        if let Err(err) =
                            sanitize_inherited_fds(3, descriptor_limit, FdSanitizeMode::SetCloexec)
                        {
                            // Terminate the already-forked watchdog in our process group before returning error.
                            libc::kill(-group, libc::SIGKILL);
                            return Err(err.to_io_error());
                        }
                    }
                }
                Ok(())
            });
        }
        Ok(Self {
            owner: Some(owner),
            reader: Some(reader),
            process_group: None,
            terminating: false,
        })
    }

    pub(crate) fn attach(&mut self, child: &Child) -> io::Result<()> {
        self.process_group = Some(child.id() as libc::pid_t);
        self.reader.take();
        Ok(())
    }

    pub(crate) fn terminate(&mut self) {
        if !self.terminating
            && let Some(group) = self.process_group
        {
            // Explicit cleanup is immediate; the ownership pipe covers abrupt
            // core death when this code cannot run.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        self.terminating = true;
        self.owner.take();
        self.reader.take();
    }

    pub(crate) fn terminate_confirmed(
        &mut self,
        child: &mut Child,
        deadline: std::time::Instant,
    ) -> io::Result<()> {
        self.terminate();
        termination::wait(child, self.process_group, deadline)?;
        self.process_group.take();
        Ok(())
    }
}

impl Drop for ProcessContainment {
    fn drop(&mut self) {
        self.terminate();
    }
}

pub(super) fn run_plugin_watchdog(mut args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let Some(group) = args
        .next()
        .and_then(|value| value.to_str().and_then(|s| s.parse::<libc::pid_t>().ok()))
        .filter(|&pid| pid > 0)
    else {
        return 1;
    };
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"taomni-watchdog".as_ptr(), 0, 0, 0);
        wait_pipe_and_kill_group(group)
    }
}

unsafe fn watchdog(
    reader: RawFd,
    group: libc::pid_t,
    descriptor_limit: libc::rlim_t,
    executable: Option<*const libc::c_char>,
) -> ! {
    // The std::process exec-error pipe must not survive here: Command::spawn
    // waits for it to close. Do not preserve inherited stdin/stdout either.
    if reader != 3 && unsafe { libc::dup2(reader, 3) } == -1 {
        unsafe {
            libc::kill(-group, libc::SIGKILL);
            libc::_exit(127);
        }
    }
    // pipe2 sets O_CLOEXEC; when reader already landed on fd 3, dup2 was skipped,
    // so clear FD_CLOEXEC explicitly before execv keeps the ownership read pipe open.
    if unsafe { libc::fcntl(3, libc::F_SETFD, 0) } == -1 {
        unsafe {
            libc::kill(-group, libc::SIGKILL);
            libc::_exit(127);
        }
    }
    for descriptor in 0..3 {
        unsafe { libc::close(descriptor) };
    }
    if unsafe { sanitize_inherited_fds(4, descriptor_limit, FdSanitizeMode::Close) }.is_err() {
        // Cannot guarantee FD isolation on watchdog; tear down the group rather than leaking descriptors.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
            libc::_exit(127);
        }
    }
    unsafe { super::watchdog_unix::redirect_stdio_to_devnull() };
    if let Some(path) = executable {
        let mut group_buf = [0u8; 32];
        let group_arg = super::watchdog_unix::format_pid_nul(group, &mut group_buf);
        let argv = [
            super::watchdog_unix::WATCHDOG_ARGV0.as_ptr(),
            super::watchdog_unix::WATCHDOG_ARG.as_ptr(),
            group_arg,
            std::ptr::null(),
        ];
        unsafe {
            libc::execv(path, argv.as_ptr());
        }
    }
    unsafe { wait_pipe_and_kill_group(group) }
}

unsafe fn wait_pipe_and_kill_group(group: libc::pid_t) -> ! {
    let mut byte = 0u8;
    loop {
        let read = unsafe { libc::read(3, (&mut byte as *mut u8).cast(), 1) };
        if read == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if read <= 0 {
            unsafe {
                libc::kill(-group, libc::SIGKILL);
                libc::_exit(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_ascii_fd_names_and_rejects_dots_or_overflow() {
        assert_eq!(parse_ascii_fd(b"0"), Some(0));
        assert_eq!(parse_ascii_fd(b"3"), Some(3));
        assert_eq!(parse_ascii_fd(b"65535"), Some(65535));
        assert_eq!(parse_ascii_fd(b"."), None);
        assert_eq!(parse_ascii_fd(b".."), None);
        assert_eq!(parse_ascii_fd(b""), None);
        assert_eq!(parse_ascii_fd(b"-1"), None);
        assert_eq!(parse_ascii_fd(b"99999999999999"), None);
    }

    #[test]
    fn covers_sparse_high_fds_when_close_range_fails_with_enosys_einval_or_eperm() {
        for errno in [libc::ENOSYS, libc::EINVAL, libc::EPERM] {
            let mut applied = Vec::new();
            let result = sanitize_fds_with(
                3,
                1_048_576,
                FdSanitizeMode::SetCloexec,
                |_min, _mode| CloseRangeOutcome::UnsupportedOrDenied(errno),
                |visit| {
                    for fd in [0, 1, 2, 3, 17, 50_000, 524_288] {
                        visit(fd)?;
                    }
                    Ok(())
                },
                |fd, mode| {
                    assert_eq!(mode, FdSanitizeMode::SetCloexec);
                    applied.push(fd);
                    Ok(())
                },
            );
            assert_eq!(result, Ok(()));
            assert_eq!(applied, vec![3, 17, 50_000, 524_288]);
        }
    }

    #[test]
    fn restricted_proc_scans_small_nofile_completely_and_fails_cleanly_on_large_nofile() {
        let mut scanned = Vec::new();
        let small = sanitize_fds_with(
            4,
            10,
            FdSanitizeMode::Close,
            |_min, _mode| CloseRangeOutcome::UnsupportedOrDenied(libc::ENOSYS),
            |_visit| Err(libc::EACCES),
            |fd, mode| {
                assert_eq!(mode, FdSanitizeMode::Close);
                scanned.push(fd);
                Ok(())
            },
        );
        assert_eq!(small, Ok(()));
        assert_eq!(scanned, vec![4, 5, 6, 7, 8, 9]);

        let large = sanitize_fds_with(
            4,
            1_048_576,
            FdSanitizeMode::Close,
            |_min, _mode| CloseRangeOutcome::UnsupportedOrDenied(libc::EPERM),
            |_visit| Err(libc::EACCES),
            |_fd, _mode| Ok(()),
        );
        assert_eq!(
            large,
            Err(SanitizeError::RestrictedProcAndLargeNofile {
                close_range_errno: libc::EPERM,
                proc_errno: libc::EACCES,
            })
        );
    }

    #[test]
    fn raw_proc_self_fd_enumerator_finds_open_fd_and_skips_its_own_dir_fd() {
        let file = std::fs::File::open("/dev/null").expect("open /dev/null");
        let target_fd = file.as_raw_fd();
        let mut seen = Vec::new();
        let res = unsafe {
            enumerate_proc_self_fd_raw(|fd| {
                seen.push(fd);
                Ok(())
            })
        };
        assert_eq!(res, Ok(()));
        assert!(seen.contains(&target_fd));
        drop(file);
    }

    #[test]
    fn containment_spawns_clean_child_and_propagates_exec_failure() {
        let mut ok_cmd = Command::new("/bin/true");
        let mut containment = ProcessContainment::prepare(&mut ok_cmd).expect("prepare");
        let mut child = ok_cmd.spawn().expect("spawn /bin/true");
        containment.attach(&child).expect("attach");
        let status = child.wait().expect("wait");
        assert!(status.success());

        let mut bad_cmd = Command::new("/nonexistent/taomni-plugin-host-missing");
        let _bad_containment = ProcessContainment::prepare(&mut bad_cmd).expect("prepare bad");
        let err = bad_cmd.spawn().expect_err("exec must fail cleanly");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
