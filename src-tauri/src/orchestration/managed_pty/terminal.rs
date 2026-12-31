//! Linux allocates a new master/slave pair for every dispatch. The actor
//! never opens a terminal selected by path, desktop tab or user input.
use super::{
    Result, denied,
    images::{CHECK, Programs, Sources},
    screen::Screen,
};
use crate::orchestration::{linux_sandbox, provider_guard::PreparedCommand, pty_catalog::Preset};
use std::{
    fs::File,
    io::{self, ErrorKind, Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
    process::Stdio,
};
use tokio::process::Command;

pub(super) fn pair() -> Result<(File, File)> {
    // O_CLOEXEC from allocation avoids exposing either end to a concurrent
    // launch. Only the three explicitly duplicated slave streams survive.
    let raw = unsafe {
        libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_CLOEXEC)
    };
    if raw < 0 {
        return Err(denied());
    }
    let master = unsafe { File::from_raw_fd(raw) };
    if unsafe { libc::grantpt(raw) != 0 || libc::unlockpt(raw) != 0 } {
        return Err(denied());
    }
    // Ask the kernel for this master's peer. Never reopen a /dev/pts path
    // in a different mount namespace, even when the ioctl is unavailable.
    let peer = unsafe {
        libc::ioctl(
            raw,
            libc::TIOCGPTPEER,
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        )
    };
    if peer < 0 {
        return Err(denied());
    }
    // SAFETY: successful TIOCGPTPEER returned a fresh owned descriptor.
    let slave = unsafe { File::from_raw_fd(peer) };
    if raw < 3 || peer < 3 {
        return Err(denied());
    }
    let size = libc::winsize {
        ws_row: super::viewport::ROWS,
        ws_col: super::viewport::COLUMNS,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ, &size) } != 0 {
        return Err(denied());
    }
    Ok((master, slave))
}

pub(super) fn command(
    preset: &Preset,
    programs: Programs,
    root: &Path,
    slave: File,
) -> Result<(PreparedCommand, Sources)> {
    let mut cmd = Command::new(linux_sandbox::BWRAP);
    cmd.env_clear()
        .current_dir("/")
        .env("LANG", "C.UTF-8")
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm-256color")
        .args(linux_sandbox::base_args())
        .args([
            "--tmpfs",
            "/home",
            "--dir",
            "/home/worker",
            "--setenv",
            "HOME",
            "/home/worker",
            "--dir",
            "/run/taomni",
        ]);
    let sources = programs.mount(&mut cmd);
    cmd.arg("--ro-bind")
        .arg(root)
        .arg("/workspace")
        .args([
            "--chdir",
            "/workspace",
            "--",
            CHECK,
            "--taomni-verified-worker-v1",
            "pty",
        ])
        .arg(&preset.worker_sha256)
        .stdin(Stdio::from(slave.try_clone().map_err(|_| denied())?))
        .stdout(Stdio::from(slave.try_clone().map_err(|_| denied())?))
        .stderr(Stdio::from(slave))
        .kill_on_drop(true)
        .process_group(0);
    Ok((PreparedCommand::isolated_process(cmd), sources))
}

pub(super) enum ReadStatus {
    Current,
    Pending,
    Eof,
}

pub(super) fn drain(mut master: &File, screen: &mut Screen) -> Result<ReadStatus> {
    let mut bytes = zeroize::Zeroizing::new([0u8; 4096]);
    for _ in 0..16 {
        match master.read(bytes.as_mut_slice()) {
            Ok(0) => return Ok(ReadStatus::Eof),
            Ok(n) => screen.push(&bytes[..n])?,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(ReadStatus::Current),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            // Linux returns EIO on the master after the last slave closes.
            Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(ReadStatus::Eof),
            Err(_) => return Err(denied()),
        }
    }
    Ok(ReadStatus::Pending)
}

pub(super) fn write_line(mut master: &File, prompt: &str) -> io::Result<usize> {
    let line = zeroize::Zeroizing::new(format!("{prompt}\r"));
    // A partial nonblocking write is an unknown effect. Never resend.
    master.write(line.as_bytes())
}

pub(super) trait Endpoint: Send {
    fn drain_into(&self, screen: &mut Screen) -> Result<ReadStatus>;
    fn send_line(&self, prompt: &str) -> io::Result<usize>;
}

impl Endpoint for File {
    fn drain_into(&self, screen: &mut Screen) -> Result<ReadStatus> {
        drain(self, screen)
    }
    fn send_line(&self, prompt: &str) -> io::Result<usize> {
        write_line(self, prompt)
    }
}
