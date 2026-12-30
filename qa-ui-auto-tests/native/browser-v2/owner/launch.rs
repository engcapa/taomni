//! One desktop, one private control and at most one live isolated engine.
//! No plugin or renderer supplies a path, option, URI, environment or command.
use super::{containment::ProcessContainment, ensure, pinned};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum Entry {
    Host,
    Direct,
    Display,
    HostedDisplay,
}

impl Entry {
    fn parse(value: &[u8]) -> io::Result<Self> {
        match value {
            b"open/host" => Ok(Self::Host),
            b"open/direct" => Ok(Self::Direct),
            b"open/display-blank" => Ok(Self::Display),
            b"open/host-display-blank" => Ok(Self::HostedDisplay),
            _ => Err(io::Error::other("unknown launch mode")),
        }
    }
}

fn send(peer: &UnixDatagram, message: &[u8]) -> io::Result<()> {
    ensure(peer.send(message)? == message.len())
}

fn packet(peer: &UnixDatagram) -> io::Result<Vec<u8>> {
    let mut value = [0; 64];
    let size = peer.recv(&mut value)?;
    ensure(size > 0 && size < value.len())?;
    Ok(value[..size].to_owned())
}

fn command(entry: Entry, reopened: bool) -> io::Result<Command> {
    let display = std::env::var("QA_CHILD_SCREEN").unwrap_or_default();
    let number = display.strip_prefix(':').unwrap_or("");
    ensure(
        (1..=5).contains(&number.len())
            && !number.starts_with('0')
            && number.bytes().all(|b| b.is_ascii_digit())
            && std::env::var("DISPLAY").ok().as_deref() != Some(display.as_str()),
    )?;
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
        },
    ]);
    Ok(cmd)
}

fn expect(stream: &mut ChildStdout, frame: &[u8], limit: Instant) -> io::Result<()> {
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

fn session(child: &mut Child, peer: &UnixDatagram, can_lose: bool) -> io::Result<bool> {
    super::kernel::bind(peer, child.id())?;
    let output = child.stdout.as_mut().expect("piped output");
    let deadline = Instant::now() + Duration::from_secs(38);
    expect(output, b"blank\n", deadline)?;
    send(peer, b"blank")?;
    peer.set_read_timeout(Some(Duration::from_secs(8)))?;
    let (request, response, lost): (&[u8], &[u8], bool) = match packet(peer)?.as_slice() {
        b"close" => (b"close\n", b"closed\n", false),
        b"entry-loss" if can_lose => (b"entry-loss\n", b"lost\n", true),
        _ => return Err(io::Error::other("invalid owner action")),
    };
    child
        .stdin
        .take()
        .expect("piped input")
        .write_all(request)?;
    expect(output, response, deadline)?;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure(status.success())?;
            break;
        }
        ensure(Instant::now() < deadline)?;
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(lost)
}

fn launch(entry: Entry, peer: &UnixDatagram, reopened: bool) -> io::Result<bool> {
    pinned::check()?;
    let mut cmd = command(entry, reopened)?;
    let mut owner = ProcessContainment::prepare(&mut cmd)?;
    let mut child = cmd.spawn()?;
    owner.attach(&child)?;
    let can_lose = !reopened && matches!(entry, Entry::Display | Entry::HostedDisplay);
    let result = session(&mut child, peer, can_lose);
    owner.terminate_confirmed(&mut child, Instant::now() + Duration::from_secs(5))?;
    result
}

pub fn run(peer: &UnixDatagram) -> io::Result<()> {
    send(peer, b"desktop")?;
    let entry = Entry::parse(&packet(peer)?)?;
    if launch(entry, peer, false)? {
        // No automatic retry. Only this exact desktop may reopen the same
        // signed entry once, after confirmation of the previous teardown.
        send(peer, b"loss-reaped")?;
        ensure(packet(peer)? == b"reopen")?;
        ensure(!launch(entry, peer, true)?)?;
    }
    send(peer, b"reaped")
}
