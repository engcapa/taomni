//! The same fail-closed base mount/namespace plan is used for the production
//! provider launcher, controlled commands and the executable capability probe.
use std::ffi::OsString;
use std::path::Path;

// Both offline transports pass executable bytes through the same boundary.
#[path = "acp_linux_executable.rs"]
pub(super) mod executable;

pub(super) const BWRAP: &str = "/usr/bin/bwrap";
const SYSTEM_READ_ROOTS: &[&str] = &[
    "/usr",
    "/lib",
    "/lib64",
    "/bin",
    "/etc/ssl",
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/ld.so.cache",
];

// Offline commands do not need host names, trust stores, local software
// trees, or the rest of /usr. Keep distro runtimes and compiler support.
const JOB_READ_ROOTS: &[&str] = &[
    "/usr/bin",
    "/usr/lib",
    "/usr/lib64",
    "/usr/libexec",
    "/usr/include",
    "/usr/share",
    "/lib",
    "/lib64",
    "/bin",
    "/etc/ld.so.cache",
];

pub(super) fn base_args() -> Vec<OsString> {
    mounts(None, SYSTEM_READ_ROOTS)
}

/// The scratch volume for an approved workspace job is never a host bind.
pub(super) fn limited_args(bytes: u64) -> Vec<OsString> {
    mounts(Some(bytes), JOB_READ_ROOTS)
}

/// Inference can load the dynamic runtime. No host programs, sources,
/// trust stores, proxy settings or home directories are mounted.
pub(super) fn inference_args() -> Vec<OsString> {
    mounts(
        Some(8 * 1024 * 1024),
        &[
            "/usr/lib",
            "/usr/lib64",
            "/lib",
            "/lib64",
            "/etc/ld.so.cache",
        ],
    )
}

fn mounts(size: Option<u64>, roots: &[&str]) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--die-with-parent",
        "--unshare-all",
        "--unshare-user",
        "--unshare-pid",
        "--disable-userns",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if let Some(bytes) = size {
        args.extend([OsString::from("--size"), OsString::from(bytes.to_string())]);
    }
    args.extend([OsString::from("--tmpfs"), OsString::from("/tmp")]);
    for src in roots {
        if Path::new(src).exists() {
            args.extend(["--ro-bind".into(), (*src).into(), (*src).into()]);
        }
    }
    args
}

pub(super) fn is_safe_worktree(root: &Path) -> bool {
    root.is_absolute()
        && root != Path::new("/tmp")
        && root != Path::new("/home")
        && !std::env::var_os("HOME").is_some_and(|home| {
            Path::new(&home)
                .canonicalize()
                .is_ok_and(|home| home.starts_with(root))
        })
        && ![
            "/usr",
            "/lib",
            "/lib64",
            "/bin",
            "/etc",
            "/proc",
            "/dev",
            "/sys",
            "/home/worker",
        ]
        .iter()
        .any(|p| root.starts_with(p) || Path::new(p).starts_with(root))
}

#[test]
fn base_sandbox_never_mounts_the_host_root_or_home() {
    let args = base_args();
    assert!(!args.contains(&OsString::from("/")));
    assert!(!args.contains(&OsString::from("/home")));
    assert!(!args.contains(&OsString::from("--share-net")));
    assert!(args.contains(&OsString::from("--unshare-pid")));
    assert!(!is_safe_worktree(Path::new("/")));
    assert!(!is_safe_worktree(Path::new("/home")));
    assert!(!is_safe_worktree(Path::new("/usr/lib")));
    assert!(is_safe_worktree(Path::new("/tmp/qa/worktree")));
}

#[test]
fn r141_job_mounts_omit_network_settings_local_tools_and_host_workspaces() {
    let args = limited_args(512);
    for excluded in [
        "/usr",
        "/usr/local",
        "/etc/ssl",
        "/etc/hosts",
        "/etc/resolv.conf",
        "/home",
        "/",
        "--share-net",
        "--bind",
    ] {
        assert!(!args.contains(&OsString::from(excluded)));
    }
    for flag in [
        "--unshare-all",
        "--unshare-pid",
        "--disable-userns",
        "--die-with-parent",
    ] {
        assert!(args.contains(&OsString::from(flag)));
    }
    let index = args.iter().position(|s| s == "--size").unwrap();
    assert_eq!(
        args[index + 1..index + 4],
        ["512", "--tmpfs", "/tmp"].map(OsString::from)
    );
}
