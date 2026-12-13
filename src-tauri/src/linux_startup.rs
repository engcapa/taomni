//! Linux desktop startup workarounds and inherited-FD cleanup.
//!
//! Called from `main()` before any threads or WebKit subprocesses start.

use std::path::Path;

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

/// Returns `true` when an inherited file descriptor target (`fd >= 3`) matches
/// a descriptor known to be opened without `O_CLOEXEC` by a parent Linux
/// Taomni/WebKitGTK process (for example across an in-place update relaunch).
pub fn is_leaked_relaunch_fd_target(target: &Path, current_pid: u32) -> bool {
    let Some(raw) = target.to_str() else {
        return false;
    };
    if raw == "/proc/meminfo" || raw == "/proc/zoneinfo" || raw.starts_with("/sys/fs/cgroup/") {
        return true;
    }
    if let Some(rest) = raw.strip_prefix("/proc/")
        && let Some((pid_part, _)) = rest.split_once('/')
        && let Ok(pid) = pid_part.parse::<u32>()
        && pid != current_pid
    {
        return true;
    }
    is_leaked_font_target(raw)
}

fn is_leaked_font_target(raw: &str) -> bool {
    let in_font_dir = raw.starts_with("/usr/share/fonts/")
        || raw.starts_with("/usr/local/share/fonts/")
        || raw.contains("/.fonts/")
        || raw.contains("/.local/share/fonts/");
    if !in_font_dir {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    lower.ends_with(".ttf")
        || lower.ends_with(".ttc")
        || lower.ends_with(".otf")
        || lower.ends_with(".woff")
        || lower.ends_with(".woff2")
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
fn close_leaked_relaunch_fds() -> usize {
    let current_pid = std::process::id();
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return 0;
    };
    let mut to_close = Vec::new();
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
        if let Ok(target) = std::fs::read_link(entry.path())
            && is_leaked_relaunch_fd_target(&target, current_pid)
        {
            to_close.push(fd);
        }
    }
    // Drop the ReadDir handle before closing any descriptor.
    let mut closed = 0;
    for fd in to_close {
        if unsafe { libc::close(fd) } == 0 {
            closed += 1;
        }
    }
    closed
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
        assert!(!is_leaked_relaunch_fd_target(
            Path::new("/proc/228068/cgroup"),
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
            Path::new("/home/user/.fonts/Roboto-Regular.ttf"),
            self_pid
        ));
        // Must never touch pipes, sockets, lock files, or user documents.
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
    fn close_leaked_relaunch_fds_closes_inherited_proc_meminfo_fd() {
        use std::os::fd::IntoRawFd;
        let leaked = std::fs::File::open("/proc/meminfo").expect("open /proc/meminfo");
        let raw_fd = leaked.into_raw_fd();
        assert!(raw_fd >= 3);
        let closed = close_leaked_relaunch_fds();
        assert!(closed >= 1);
        // Verify the descriptor is actually closed (EBADF).
        assert_eq!(unsafe { libc::fcntl(raw_fd, libc::F_GETFD) }, -1);
    }
}
