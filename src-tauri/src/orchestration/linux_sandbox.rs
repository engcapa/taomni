//! The same fail-closed base mount/namespace plan is used for the production
//! provider launcher, controlled commands and the executable capability probe.
use std::ffi::OsString;
use std::path::Path;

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

pub(super) fn base_args(share_network: bool) -> Vec<OsString> {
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
        "--tmpfs",
        "/tmp",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if share_network {
        args.push("--share-net".into());
    }
    for src in SYSTEM_READ_ROOTS {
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
    let args = base_args(false);
    assert!(!args.contains(&OsString::from("/")));
    assert!(!args.contains(&OsString::from("/home")));
    assert!(!args.contains(&OsString::from("--share-net")));
    assert!(args.contains(&OsString::from("--unshare-pid")));
    assert!(!is_safe_worktree(Path::new("/")));
    assert!(!is_safe_worktree(Path::new("/home")));
    assert!(!is_safe_worktree(Path::new("/usr/lib")));
    assert!(is_safe_worktree(Path::new("/tmp/qa/worktree")));
}
