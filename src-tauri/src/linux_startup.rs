//! Linux desktop startup workarounds and inherited-FD cleanup.
//!
//! Called from `main()` before any threads or WebKit subprocesses start.

use std::path::{Path, PathBuf};

/// Default JavaScriptCore options applied on Linux desktop launch when the user
/// has not explicitly overridden them in the process environment.
pub const LINUX_JSC_ENV_DEFAULTS: &[(&str, &str)] = &[
    // WebKitGTK's optimizing Wasm tier can trap in B3 register allocation
    // while opening Craft documents. Keep the Wasm baseline tier and JS JIT.
    ("JSC_useOMGJIT", "false"),
    // WebKitGTK 2.52.x hits WebKit Bug #323583: VM::deleteAllCode() under
    // memory pressure clears RegExp JIT state while a concurrent DFG worker
    // compiles RegExpTestInline, causing a NULL+0x50 SIGSEGV. Setting the
    // inline codesize threshold to 0 skips RegExpTestInline while keeping
    // JS DFG/FTL JIT and Yarr RegExp JIT enabled.
    ("JSC_maximumRegExpTestInlineCodesize", "0"),
];

const DELETED_SUFFIX: &str = " (deleted)";
const FONT_EXTENSIONS: &[&str] = &[".ttf", ".ttc", ".otf", ".woff", ".woff2"];

/// Strip Linux's kernel-appended ` (deleted)` marker from `/proc/self/fd/*` readlink targets.
fn strip_deleted_suffix(raw: &str) -> &str {
    raw.strip_suffix(DELETED_SUFFIX).unwrap_or(raw)
}

/// Returns `true` when an inherited file descriptor target (`fd >= 3`) matches
/// a descriptor known to be opened without `O_CLOEXEC` by a parent Linux
/// Taomni/WebKitGTK process (for example across an in-place update relaunch).
pub fn is_leaked_relaunch_fd_target(target: &Path, current_pid: u32) -> bool {
    let Some(raw) = target.to_str() else {
        return false;
    };
    let clean = strip_deleted_suffix(raw);
    if clean == "/proc/meminfo" || clean == "/proc/zoneinfo" || clean.starts_with("/sys/fs/cgroup/")
    {
        return true;
    }
    if let Some(rest) = clean.strip_prefix("/proc/")
        && let Some((pid_part, _)) = rest.split_once('/')
        && let Ok(pid) = pid_part.parse::<u32>()
        && pid != current_pid
    {
        return true;
    }
    is_leaked_font_target(clean)
}

fn is_leaked_font_target(clean: &str) -> bool {
    if !clean.starts_with('/') {
        return false;
    }
    let in_font_dir = clean.starts_with("/usr/share/fonts/")
        || clean.starts_with("/usr/local/share/fonts/")
        || clean.contains("/.fonts/")
        || clean.contains("/.local/share/fonts/");
    if !in_font_dir {
        return false;
    }
    let Some(file_name) = Path::new(clean).file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = file_name.to_ascii_lowercase();
    FONT_EXTENSIONS
        .iter()
        .any(|ext| lower.len() > ext.len() && lower.ends_with(ext))
}

#[cfg(target_os = "linux")]
fn apply_env_defaults_with<G, S>(mut get: G, mut set: S)
where
    G: FnMut(&str) -> Option<std::ffi::OsString>,
    S: FnMut(&str, &str),
{
    for &(key, value) in LINUX_JSC_ENV_DEFAULTS {
        if get(key).is_none() {
            set(key, value);
        }
    }
}

/// Apply Linux WebKitGTK environment defaults and close inherited leaked FDs.
///
/// # Safety
/// Must be called early in `main()` before spawning any background threads,
/// because `std::env::set_var` requires single-threaded execution on Unix.
#[cfg(target_os = "linux")]
pub unsafe fn prepare_desktop_environment() {
    apply_env_defaults_with(
        |key| std::env::var_os(key),
        |key, value| {
            // SAFETY: Caller guarantees no threads have been spawned yet.
            unsafe { std::env::set_var(key, value) };
        },
    );
    close_leaked_relaunch_fds();
}

#[cfg(target_os = "linux")]
fn enumerate_proc_self_fds() -> Vec<(libc::c_int, PathBuf)> {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(fd) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<libc::c_int>().ok())
        else {
            continue;
        };
        if fd < 3 {
            continue;
        }
        if let Ok(target) = std::fs::read_link(entry.path()) {
            found.push((fd, target));
        }
    }
    // `entries` (ReadDir FD) is dropped before returning so closing never races it.
    found
}

#[cfg(target_os = "linux")]
fn select_leaked_relaunch_fds(
    entries: &[(libc::c_int, PathBuf)],
    current_pid: u32,
) -> Vec<libc::c_int> {
    entries
        .iter()
        .filter(|(fd, target)| *fd >= 3 && is_leaked_relaunch_fd_target(target, current_pid))
        .map(|(fd, _)| *fd)
        .collect()
}

#[cfg(target_os = "linux")]
fn close_leaked_relaunch_fds_with<E, C>(enumerate: E, mut close_fd: C, current_pid: u32) -> usize
where
    E: FnOnce() -> Vec<(libc::c_int, PathBuf)>,
    C: FnMut(libc::c_int) -> bool,
{
    let descriptors = enumerate();
    let targets = select_leaked_relaunch_fds(&descriptors, current_pid);
    let mut closed = 0;
    for fd in targets {
        if close_fd(fd) {
            closed += 1;
        }
    }
    closed
}

#[cfg(target_os = "linux")]
fn close_leaked_relaunch_fds() -> usize {
    close_leaked_relaunch_fds_with(
        enumerate_proc_self_fds,
        |fd| unsafe { libc::close(fd) == 0 },
        std::process::id(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn leaked_relaunch_fd_predicate_matches_parent_webkit_descriptors_only() {
        let self_pid = 228_068;
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/proc/4015067/cgroup"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/proc/4015067/cgroup (deleted)"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/proc/228068/cgroup"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/proc/228068/fd/3"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/proc/meminfo"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/proc/zoneinfo"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/sys/fs/cgroup/user.slice/user-1000.slice/session-c8.scope/memory.current"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc (deleted)"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/home/user/.fonts/Roboto-Regular.ttf (deleted)"),
            self_pid
        ));
        assert!(is_leaked_relaunch_fd_target(
            Path::new("/home/user/.local/share/fonts/Inter.woff2"),
            self_pid
        ));

        // Reject similar directory names, non-fonts in font directories, pipes, sockets, and user files.
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/usr/share/fonts-extra/Roboto.ttf"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/home/user/.fonts-backup/Roboto.ttf"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/usr/share/fonts/fonts.conf"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/usr/share/fonts/.ttf"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("pipe:[171227648]"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("socket:[171226747]"),
            self_pid
        ));
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/home/user/.local/share/com.taomni.app/.profile-use.lock"),
            self_pid
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_jsc_defaults_populate_missing_and_preserve_explicit_overrides() {
        use std::cell::RefCell;

        let env_map: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
        apply_env_defaults_with(
            |key| env_map.borrow().get(key).map(Into::into),
            |key, value| {
                env_map
                    .borrow_mut()
                    .insert(key.to_owned(), value.to_owned());
            },
        );
        assert_eq!(
            env_map.borrow().get("JSC_useOMGJIT").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            env_map
                .borrow()
                .get("JSC_maximumRegExpTestInlineCodesize")
                .map(String::as_str),
            Some("0")
        );

        let overridden = RefCell::new(HashMap::from([
            ("JSC_useOMGJIT".to_owned(), "true".to_owned()),
            (
                "JSC_maximumRegExpTestInlineCodesize".to_owned(),
                "500".to_owned(),
            ),
        ]));
        apply_env_defaults_with(
            |key| overridden.borrow().get(key).map(Into::into),
            |key, value| {
                overridden
                    .borrow_mut()
                    .insert(key.to_owned(), value.to_owned());
            },
        );
        assert_eq!(
            overridden.borrow().get("JSC_useOMGJIT").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            overridden
                .borrow()
                .get("JSC_maximumRegExpTestInlineCodesize")
                .map(String::as_str),
            Some("500")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn virtual_fd_cleanup_closes_only_leaked_targets_without_touching_real_process_fds() {
        let virtual_fds = vec![
            (0, PathBuf::from("/proc/meminfo")),
            (2, PathBuf::from("/usr/share/fonts/a.ttf")),
            (7, PathBuf::from("/proc/meminfo")),
            (11, PathBuf::from("/proc/999999/cgroup")),
            (12, PathBuf::from("/proc/4242/cgroup")),
            (15, PathBuf::from("/usr/share/fonts/Inter.otf (deleted)")),
            (19, PathBuf::from("/usr/share/fonts-extra/Inter.otf")),
            (21, PathBuf::from("/home/me/work/notes.md")),
            (4096, PathBuf::from("/home/me/.fonts/Mono.ttf (deleted)")),
        ];
        let mut closed = Vec::new();
        let count = close_leaked_relaunch_fds_with(
            || virtual_fds,
            |fd| {
                closed.push(fd);
                true
            },
            4242,
        );
        assert_eq!(count, 4);
        assert_eq!(closed, vec![7, 11, 15, 4096]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn isolated_child_process_closes_inherited_meminfo_fd_without_affecting_test_runner() {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;

        // When invoked inside the isolated helper child, run the real cleanup on the inherited FD only.
        if let Ok(raw) = std::env::var("TAOMNI_TEST_ISOLATED_MEMINFO_FD") {
            let fd: libc::c_int = raw.parse().expect("valid inherited fd");
            assert_ne!(unsafe { libc::fcntl(fd, libc::F_GETFD) }, -1);
            let closed = close_leaked_relaunch_fds();
            assert!(closed >= 1);
            assert_eq!(unsafe { libc::fcntl(fd, libc::F_GETFD) }, -1);
            return;
        }

        // Parent test spawns a dedicated child process holding a non-CLOEXEC /proc/meminfo FD.
        let leaked = std::fs::File::open("/proc/meminfo").expect("open /proc/meminfo");
        let leaked_fd = leaked.as_raw_fd();
        let exe = std::env::current_exe().expect("test binary path");
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--exact")
            .arg("linux_startup::tests::isolated_child_process_closes_inherited_meminfo_fd_without_affecting_test_runner")
            .arg("--nocapture")
            .env("TAOMNI_TEST_ISOLATED_MEMINFO_FD", leaked_fd.to_string());
        unsafe {
            cmd.pre_exec(move || {
                let flags = libc::fcntl(leaked_fd, libc::F_GETFD);
                if flags == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::fcntl(leaked_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let status = cmd.status().expect("spawn isolated child");
        assert!(status.success(), "isolated child failed: {status}");
        // Parent runner's own FD must still be intact.
        assert_ne!(unsafe { libc::fcntl(leaked_fd, libc::F_GETFD) }, -1);
        drop(leaked);
    }
}
