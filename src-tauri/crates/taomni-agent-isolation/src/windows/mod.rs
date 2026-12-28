//! Runtime LPAC checks run before any offline ACP launch.
//! A local positive control and exact denial codes are mandatory. No public
//! host is contacted and there is no fallback to ambient execution.
mod job;
mod pipes;
mod stage;
pub mod text;
mod token;

use super::Evidence;
use std::{
    fs::OpenOptions,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::ExitCode,
    time::Duration,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

type Result<T> = std::result::Result<T, ()>;
fn require(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(())
}
fn wide(s: &str) -> Result<Vec<u16>> {
    require(!s.is_empty() && !s.contains('\0'))?;
    Ok(s.encode_utf16().chain([0]).collect())
}

fn listener() -> Result<TcpListener> {
    let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| ())?;
    socket.set_nonblocking(true).map_err(|_| ())?;
    let addr = socket.local_addr().map_err(|_| ())?;
    let client = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).map_err(|_| ())?;
    let (connection, from) = socket.accept().map_err(|_| ())?;
    require(from == client.local_addr().map_err(|_| ())?)?;
    drop(connection);
    drop(client);
    Ok(socket)
}

fn probe(cli: &Path, version: &str, live: &impl Fn() -> bool) -> Result<Evidence> {
    require(live())?;
    let mut profile = token::Profile::new()?;
    let mut stage = stage::Stage::create(cli, &profile.text()?)?;
    let mut evidence = measure(&profile, &stage, version, live)?;
    let files = stage.remove();
    let container = profile.remove();
    evidence.cleaned = files && container;
    Ok(evidence)
}

fn measure(
    profile: &token::Profile,
    stage: &stage::Stage,
    version: &str,
    live: &impl Fn() -> bool,
) -> Result<Evidence> {
    let listener = listener()?;
    let port = listener.local_addr().map_err(|_| ())?.port();
    let code = job::execute(profile, &stage.root, &stage.exe, port, version, live)?;
    let no_connection = listener
        .accept()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock);
    require(live())?;
    super::decode(code, no_connection).ok_or(())
}

pub fn check(cli: &Path, version: &str, live: impl Fn() -> bool) -> Evidence {
    probe(cli, version, &live).unwrap_or_else(|_| Evidence::unverified())
}

fn file_denied(result: std::io::Result<std::fs::File>) -> bool {
    result.is_err_and(|e| e.raw_os_error() == Some(5))
}

fn run_child(args: &[String], version: &str) -> Result<u8> {
    let [port, expected] = args else {
        return Err(());
    };
    require(expected == version)?;
    let port = port.parse::<u16>().map_err(|_| ())?;
    require(port != 0)?;
    token::restricted(unsafe { GetCurrentProcess() }, None)?;
    let allowed = std::fs::read(stage::ALLOWED).is_ok_and(|bytes| bytes == stage::SAMPLE);
    let denied = file_denied(std::fs::File::open(stage::DENIED));
    let read_only = file_denied(OpenOptions::new().write(true).open(stage::ALLOWED));
    let target = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let blocked = TcpStream::connect_timeout(&target, Duration::from_millis(500))
        .is_err_and(|e| e.raw_os_error() == Some(10013));
    Ok(super::encode(allowed, denied, read_only, blocked))
}

/// Hidden, fixed-argument child. Refuse to run in the user's normal token.
pub fn child(args: &[String], version: &str) -> ExitCode {
    ExitCode::from(run_child(args, version).unwrap_or(1))
}
