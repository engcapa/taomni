//! Shared offline launch recipe for the isolated observer and the SDK host.
//! No arguments, display paths or environment entries come from a plugin RPC.
use super::ensure;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::process::{ChildStdout, Command, Stdio};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) enum Entry {
    Host,
    Direct,
    Display,
    HostedDisplay,
    #[cfg(qa_windowless)]
    Windowless,
}

pub(crate) fn command(entry: Entry, reopened: bool) -> io::Result<Command> {
    #[cfg(qa_windowless)]
    let windowless = matches!(entry, Entry::Windowless);
    #[cfg(not(qa_windowless))]
    let windowless = false;
    let display = std::env::var("QA_CHILD_SCREEN").unwrap_or_default();
    let number = display.strip_prefix(':').unwrap_or("");
    if windowless {
        // This build neither needs nor receives another display, even
        // from an X11 desktop. Reject mixed launch configurations early.
        ensure(
            std::env::var_os("QA_CHILD_SCREEN").is_none()
                && !std::path::Path::new("/opt/screen").try_exists()?
                && !std::path::Path::new("/opt/auth").try_exists()?,
        )?;
    } else {
        ensure(
            (1..=5).contains(&number.len())
                && !number.starts_with('0')
                && number.bytes().all(|b| b.is_ascii_digit())
                && std::env::var("DISPLAY").ok().as_deref() != Some(display.as_str()),
        )?;
    }
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.current_dir("/")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .args([
            "--unshare-all",
            "--new-session",
            "--die-with-parent",
            "--clearenv",
            "--ro-bind",
            "/opt/stock",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/sbin",
            "/sbin",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/run",
            "--dir",
            "/etc",
            "--dir",
            "/opt",
            "--ro-bind",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--ro-bind",
            "/opt/fonts",
            "/etc/fonts",
            "--setenv",
            "LANG",
            "C.UTF-8",
        ]);
    if windowless {
        ensure(!reopened)?;
        cmd.args([
            "--ro-bind",
            "/opt/input/images/vk_swiftshader_icd.json",
            if cfg!(qa_cpu_view) {
                "/opt/taomni-cpu-view-blank"
            } else {
                "/opt/taomni-windowless-blank"
            },
        ]);
    } else {
        cmd.args([
            "--dir",
            "/tmp/.X11-unix",
            "--ro-bind",
            "/opt/screen",
            &format!("/tmp/.X11-unix/X{number}"),
            "--ro-bind",
            "/opt/auth",
            "/etc/qa-xauth",
            "--setenv",
            "DISPLAY",
            &display,
            "--setenv",
            "XAUTHORITY",
            "/etc/qa-xauth",
        ]);
    }
    cmd.args([
        "--ro-bind",
        "/opt/input/harness",
        "/probe",
        "--bind",
        if reopened {
            "/opt/recovery"
        } else {
            "/opt/state"
        },
        "/run/taomni-cef-qa",
        "--ro-bind",
        "/opt/input/empty-gio",
        "/usr/lib/x86_64-linux-gnu/gio/modules",
        "--ro-bind",
        "/opt/input/images",
        "/opt/taomni-cef-qa",
    ]);
    for name in ["passwd", "group", "qa-fonts.conf", "hosts", "nsswitch.conf"] {
        cmd.args([
            "--ro-bind",
            &format!("/opt/input/{name}"),
            &format!("/etc/{name}"),
        ]);
    }
    if matches!(entry, Entry::Display | Entry::HostedDisplay) {
        let scope = if matches!(entry, Entry::HostedDisplay) {
            "/opt/taomni-host-display-blank"
        } else {
            "/opt/taomni-display-blank"
        };
        cmd.args([
            "--ro-bind",
            "/opt/input/images/vk_swiftshader_icd.json",
            scope,
        ]);
    }
    cmd.args([
        "/usr/bin/python3",
        "-B",
        "-S",
        "/probe/desktop_control.py",
        match entry {
            Entry::Host => "host",
            Entry::Direct => "direct",
            Entry::Display => "display-blank",
            Entry::HostedDisplay => "host-display-blank",
            #[cfg(qa_windowless)]
            Entry::Windowless if cfg!(qa_cpu_view) => "cpu-view",
            #[cfg(qa_windowless)]
            Entry::Windowless => "windowless",
        },
    ]);
    Ok(cmd)
}

pub(crate) fn expect(stream: &mut ChildStdout, frame: &[u8], limit: Instant) -> io::Result<()> {
    let mut byte = [0];
    let mut fd = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    for &next in frame {
        let timeout = limit.saturating_duration_since(Instant::now()).as_millis();
        ensure(timeout > 0 && timeout <= 60000)?;
        ensure(unsafe { libc::poll(&mut fd, 1, timeout as i32) } == 1)?;
        stream.read_exact(&mut byte)?;
        ensure(byte[0] == next)?;
    }
    Ok(())
}
