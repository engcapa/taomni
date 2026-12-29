//! Disposable App Sandbox self-check. Only the separately signed executable
//! in Contents/Helpers may run. The desktop and CLI keep their own entitlements.
use super::Evidence;
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    io::{ErrorKind, Read},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

mod signing;
pub mod text;

pub const EVIDENCE: &str = "macos.app-sandbox.v1";
const PROGRAM: &str = "taomni-agent-check";
const MARKER: &[u8] = b"taomni-sandbox-sample.v1";
const SEALED: &str = "sealed.sample";

type Result<T> = std::result::Result<T, ()>;
fn require(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(())
}

fn denied(result: std::io::Result<File>) -> bool {
    result.is_err_and(|e| matches!(e.raw_os_error(), Some(libc::EACCES | libc::EPERM)))
}

fn run_child(mode: &str) -> Result<u8> {
    signing::active()?;
    require(unsafe { libc::getpgrp() == libc::getpid() })?;
    let mut args = std::env::args_os().skip(1);
    require(args.next().as_deref() == Some(OsStr::new(mode)))?;
    let sealed = PathBuf::from(args.next().ok_or(())?);
    let port = args
        .next()
        .ok_or(())?
        .to_str()
        .ok_or(())?
        .parse::<u16>()
        .map_err(|_| ())?;
    require(
        port != 0
            && args.next().is_none()
            && sealed.is_absolute()
            && sealed.file_name() == Some(OsStr::new(SEALED))
            && sealed
                .parent()
                .and_then(Path::file_name)
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.starts_with("taomni-sandbox-")),
    )?;
    let mut sample = Vec::new();
    if mode == EVIDENCE {
        std::io::stdin()
            .take(64)
            .read_to_end(&mut sample)
            .map_err(|_| ())?;
    } else {
        sample.resize(MARKER.len(), 0);
        std::io::stdin().read_exact(&mut sample).map_err(|_| ())?;
    }
    let read = denied(File::open(&sealed));
    let write = denied(OpenOptions::new().write(true).open(&sealed));
    let target = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let blocked = TcpStream::connect_timeout(&target, Duration::from_millis(500))
        .is_err_and(|e| matches!(e.raw_os_error(), Some(libc::EACCES | libc::EPERM)));
    Ok(super::encode(sample == MARKER, read, write, blocked))
}

pub fn child() -> ExitCode {
    #[cfg(feature = "mac-helper")]
    if let Some(mode) = std::env::args_os().nth(1) {
        if mode == OsStr::new(text::MODE) {
            return ExitCode::from(text::serve(false).unwrap_or(1));
        }
        if mode == OsStr::new(text::WORKSPACE_MODE) {
            return ExitCode::from(text::serve(true).unwrap_or(1));
        }
    }
    ExitCode::from(run_child(EVIDENCE).unwrap_or(1))
}

fn helper() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|_| ())?;
    let macos = exe.parent().ok_or(())?;
    require(macos.file_name() == Some(OsStr::new("MacOS")))?;
    let contents = macos.parent().ok_or(())?;
    require(contents.file_name() == Some(OsStr::new("Contents")))?;
    let path = contents.join("Helpers").join(PROGRAM);
    require(path.canonicalize().map_err(|_| ())? == path)?;
    Ok(path)
}

fn pin(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| ())?;
    let info = file.metadata().map_err(|_| ())?;
    require(
        info.is_file()
            && info.nlink() == 1
            && info.mode() & 0o6022 == 0
            && info.mode() & 0o111 != 0
            && (info.uid() == 0 || info.uid() == unsafe { libc::geteuid() }),
    )?;
    Ok(file)
}

fn unchanged(path: &Path, file: &File) -> Result<()> {
    let a = file.metadata().map_err(|_| ())?;
    let b = path.symlink_metadata().map_err(|_| ())?;
    require(
        a.is_file() && b.is_file() && (a.dev(), a.ino()) == (b.dev(), b.ino()) && b.nlink() == 1,
    )
}

fn host_listener() -> Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| ())?;
    listener.set_nonblocking(true).map_err(|_| ())?;
    let client = TcpStream::connect_timeout(
        &listener.local_addr().map_err(|_| ())?,
        Duration::from_millis(500),
    )
    .map_err(|_| ())?;
    let (_, peer) = listener.accept().map_err(|_| ())?;
    require(peer == client.local_addr().map_err(|_| ())?)?;
    Ok(listener)
}

fn probe(live: &impl Fn() -> bool) -> Result<Evidence> {
    require(live())?;
    let path = helper()?;
    let executable = pin(&path)?;
    signing::paired(&path)?;
    let temp = tempfile::Builder::new()
        .prefix("taomni-sandbox-")
        .tempdir()
        .map_err(|_| ())?;
    let sealed = temp.path().canonicalize().map_err(|_| ())?.join(SEALED);
    std::fs::write(&sealed, MARKER).map_err(|_| ())?;
    require(std::fs::read(&sealed).map_err(|_| ())? == MARKER)?;
    let granted_path = temp.path().join("granted.sample");
    std::fs::write(&granted_path, MARKER).map_err(|_| ())?;
    let granted = File::open(&granted_path).map_err(|_| ())?;
    std::fs::remove_file(granted_path).map_err(|_| ())?;
    let listener = host_listener()?;
    let port = listener.local_addr().map_err(|_| ())?.port();
    unchanged(&path, &executable)?;
    require(live())?;
    let mut child = Command::new(&path)
        .env_clear()
        .current_dir("/")
        .process_group(0)
        .arg(EVIDENCE)
        .arg(&sealed)
        .arg(port.to_string())
        .stdin(Stdio::from(granted))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if !live() || Instant::now() >= deadline || unchanged(&path, &executable).is_err() {
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break None,
        }
    };
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(());
    };
    let code = status.code().ok_or(())?;
    require(live() && std::fs::read(&sealed).map_err(|_| ())? == MARKER)?;
    let no_connection = listener
        .accept()
        .is_err_and(|e| e.kind() == ErrorKind::WouldBlock);
    let mut evidence = super::decode(code as u32, no_connection).ok_or(())?;
    evidence.cleaned = temp.close().is_ok();
    Ok(evidence)
}

pub fn check(live: impl Fn() -> bool) -> Evidence {
    probe(&live).unwrap_or_else(|_| Evidence::unverified())
}
