//! Fixed positive and negative controls in the production mount plan.
//! Run outside the SQLite writer. Stop promptly on a Vault transition.
use crate::orchestration::policy::{CapabilityLevel, PlatformIsolationProbe};
use std::{
    io::ErrorKind,
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn success(command: &mut Command, live: &dyn Fn() -> bool) -> bool {
    if !live() {
        return false;
    }
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while live() && Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && live(),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

const NETWORK: &str = r#"import errno, os, socket, sys
assert os.stat('/proc/self/ns/net').st_ino != int(sys.argv[2])
assert [name for _,name in socket.if_nameindex()] == ['lo']
with socket.socket() as peer:
    peer.settimeout(0.5)
    result = peer.connect_ex(('127.0.0.1', int(sys.argv[1])))
    sys.exit(0 if result in (errno.ECONNREFUSED, errno.ENETUNREACH) else 1)
"#;

pub(in crate::orchestration) fn check_linux_isolation(
    live: &dyn Fn() -> bool,
) -> PlatformIsolationProbe {
    let mut base = PlatformIsolationProbe::probe_current_host();
    use crate::orchestration::linux_sandbox::{BWRAP, base_args};
    let Ok(tmp) = tempfile::tempdir() else {
        return base;
    };
    let wt = tmp.path().join("wt");
    // A same-name sibling can be created on the private /tmp tmpfs. Put the
    // host marker inside an unmounted directory, like the native test below.
    let secret_dir = tmp.path().join("outside");
    let outside = secret_dir.join("marker");
    if std::fs::create_dir_all(&wt).is_err()
        || std::fs::create_dir(&secret_dir).is_err()
        || std::fs::write(&outside, b"fixture").is_err()
    {
        return base;
    }
    let inside_file = wt.join("ok.txt");
    // Use the actual production namespace/mount plan. The private marker must
    // be unreadable, not merely read-only. Never send a probe to an external host.
    let fs_ok = success(
        std::process::Command::new(BWRAP)
            .env_clear()
            .args(base_args())
            .arg("--bind")
            .arg(&wt)
            .arg(&wt)
            .args([
                "--",
                "/bin/sh",
                "-c",
                "printf ok > \"$1\" && [ ! -e \"$2\" ] && ! (printf nope > \"$2\") 2>/dev/null",
                "probe",
            ])
            .arg(&inside_file)
            .arg(&outside)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
        live,
    ) && std::fs::read(&inside_file).is_ok_and(|v| v == b"ok")
        && std::fs::read(&outside).is_ok_and(|v| v == b"fixture");

    let net_ok = (|| -> Option<bool> {
        use std::os::unix::fs::MetadataExt;
        if !live() {
            return None;
        }
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        listener.set_nonblocking(true).ok()?;
        let target = listener.local_addr().ok()?;
        let client = TcpStream::connect_timeout(&target, Duration::from_millis(500)).ok()?;
        let (peer, source) = listener.accept().ok()?;
        if source != client.local_addr().ok()? {
            return None;
        }
        drop(client);
        drop(peer);
        let host = std::fs::metadata("/proc/self/ns/net")
            .ok()?
            .ino()
            .to_string();
        let status = success(
            Command::new(BWRAP)
                .env_clear()
                .args(base_args())
                .args(["--", "/usr/bin/python3", "-I", "-c", NETWORK])
                .arg(target.port().to_string())
                .arg(host)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            live,
        );
        Some(
            status
                && listener
                    .accept()
                    .is_err_and(|e| e.kind() == ErrorKind::WouldBlock),
        )
    })()
    .unwrap_or(false);
    if fs_ok {
        base.filesystem_sandbox = CapabilityLevel::Supported;
        base.notes.push(
            "verified Linux bwrap private mount namespace and worktree bind enforcement".into(),
        );
    }
    if net_ok {
        base.network_isolation = CapabilityLevel::Supported;
        base.notes
            .push("verified Linux bwrap --unshare-net isolation".into());
    }
    base.evidence_version = "probe.linux-bwrap.v3".into();
    base
}
